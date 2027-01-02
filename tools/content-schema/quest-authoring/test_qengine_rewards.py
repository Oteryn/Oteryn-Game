"""Offline donor identity, schema and deterministic materialization checks."""

import copy
import json
import unittest

import qengine_rewards as q
import spike_world
from jsonschema import Draft202012Validator, ValidationError


class QuestRewards(unittest.TestCase):
    def test_between_the_lines_phillip_start(self):
        row = next(
            c
            for c in self.callbacks["callbacks"]
            if c["key"] == "oteryn:quest-reward/between-the-lines-phillip-accept"
        )
        self.assertEqual(row["npc"], "oteryn:npc.phillip")
        self.assertEqual(row["keywords"], ["yes"])
        self.assertEqual(row["minimum_level"], 200)
        self.assertTrue(row["requires_premium"])
        self.assertEqual(row["storage"][0]["set"], 1)

    def test_brotherhood_dread_lord_exchange(self):
        row = next(
            c
            for c in self.callbacks["callbacks"]
            if c["key"] == "oteryn:quest-reward/l10-brotherhood-dread-lord"
        )
        self.assertEqual(
            row["take"], [{"item": "oteryn:item.tibia.i6499", "count": 1500}]
        )
        self.assertIsNone(row["give"])
        self.assertEqual(row["achievement"], "oteryn:achievement/dread_lord")
        states = {s["track"].rsplit("/", 1)[-1]: s for s in row["storage"]}
        self.assertEqual(
            (states["outfits"]["minimum"], states["outfits"]["set"]), (3, 4)
        )
        self.assertEqual((states["door"]["minimum"], states["door"]["set"]), (0, 1))

    def test_nightmare_lord_protector_exchange_matches_committed_npc_source(self):
        row = next(
            callback
            for callback in self.callbacks["callbacks"]
            if callback["key"] == "oteryn:quest-reward/l10-nightmare-lord-protector"
        )
        self.assertEqual(
            row["take"], [{"item": "oteryn:item.tibia.i6499", "count": 1500}]
        )
        self.assertIsNone(row["give"])
        self.assertEqual(row["achievement"], "oteryn:achievement/lord_protector")
        states = {state["track"].rsplit("/", 1)[-1]: state for state in row["storage"]}
        self.assertEqual(
            (states["outfits"]["minimum"], states["outfits"]["set"]), (3, 4)
        )
        self.assertEqual((states["door"]["minimum"], states["door"]["set"]), (0, 1))
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        (offer,) = (
            offer
            for offer in offers
            if offer["npc"] == row["npc"] and offer["next_topic"] == row["topic"]
        )
        self.assertEqual(offer["storage"][0]["minimum"], 3)
        self.assertEqual(offer["requires"], row["requires"])

    def test_demon_outfits_award_true_dedication_only_on_final_addon(self):
        rewards = {
            row["key"].split("/")[-1]: row
            for row in self.callbacks["callbacks"] + self.outfit_completions
        }
        self.assertIsNone(rewards["l3-demon-base"]["achievement"])
        for addon, other_bit in [("shield", 2), ("helmet", 1)]:
            with self.subTest(addon=addon):
                name = f"l3-demon-{addon}"
                self.assertIsNone(rewards[name]["achievement"])
                complete = rewards[name + "-complete"]
                self.assertEqual(
                    complete["achievement"], "oteryn:achievement/true_dedication"
                )
                self.assertEqual(
                    complete["requires_addons"],
                    [
                        {"outfit": "oteryn:outfit.demon", "addons": other_bit},
                    ],
                )
                self.assertEqual(
                    rewards[name]["requires"][-1]["maximum"] + 1,
                    complete["requires"][-1]["minimum"],
                )

    def test_every_outfit_addon_slot_has_a_grant(self):
        document = self.author["document"]
        covered = {
            (key, row["target"]["addon"])
            for row in document["grant_mappings"]
            if row["target"]["kind"] == "Addon"
            for key in [row["target"]["outfit_key"], *row.get("outfit_aliases", [])]
        }
        missing = [
            (outfit["key"], addon)
            for outfit in document["outfits"]
            for addon in range(1, outfit["addon_count"] + 1)
            if (outfit["key"], addon) not in covered
        ]
        self.assertEqual(missing, [])

    def zalamon_phantom_army_callbacks(self, stage, mission, topic, keyword):
        prefix = "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/"
        tracks = {prefix + "questline": stage, prefix + "mission05": mission}
        generated = json.loads(self.outputs[q.qmech_m39.SHARD])
        chosen = json.loads(
            (q.ROOT / "content/quests/chosen-reward-callbacks.json").read_bytes()
        )
        return [
            row["key"]
            for row in generated["callbacks"] + chosen["callbacks"]
            if row["key"] not in q.qmech_m39.PHANTOM_SOURCE_ONLY
            and row["quest"] == "oteryn:quest.children_of_the_revolution_quest"
            and row["npc"] == "oteryn:npc.zalamon"
            and row["topic"] == topic
            and keyword in row["keywords"]
            and all(
                gate["minimum"] <= tracks.get(gate["track"], 0) <= gate["maximum"]
                for gate in row["storage"] + row.get("requires", [])
            )
        ]

    def test_phantom_army_saved_report_has_one_reward_owner(self):
        self.assertEqual(
            self.zalamon_phantom_army_callbacks(20, 2, 0, "mission"),
            ["oteryn:quest-reward/chosen/children/phantom-army-report"],
        )

    def test_phantom_army_partial_refuses_entry_without_battlefield_settlement(self):
        generated = json.loads(self.outputs[q.qmech_m39.SHARD])
        held = [
            row
            for row in generated["callbacks"]
            if row["key"] in q.qmech_m39.PHANTOM_SOURCE_ONLY
        ]
        self.assertEqual(len(held), 2)
        self.assertEqual({row["key"] for row in held}, q.qmech_m39.PHANTOM_SOURCE_ONLY)
        self.assertEqual(self.zalamon_phantom_army_callbacks(18, 0, 13, "yes"), [])
        self.assertEqual(self.zalamon_phantom_army_callbacks(19, 1, 0, "mission"), [])
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])
        self.assertFalse(
            any(
                offer["npc"] == "oteryn:npc.zalamon"
                and offer["next_topic"] == 13
                and "mission" in offer["keywords"]
                for offer in offers["offers"]
            )
        )

    def test_spike_offer_and_confirmation_use_the_same_level_range(self):
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        for npc, tier, minimum, maximum in [
            ("gnomilly", "upper", 25, 49),
            ("gnombold", "middle", 50, 79),
            ("gnomargery", "lower", 80, None),
        ]:
            with self.subTest(tier=tier):
                offer = next(
                    row
                    for row in offers
                    if row["npc"] == f"oteryn:npc.{npc}"
                    and row["keywords"] == ["kill"]
                    and row["next_topic"] == 24
                )
                callback = next(
                    row
                    for row in self.classic["callbacks"]
                    if row["key"] == f"oteryn:quest-reward/l12-spike-{tier}-accept"
                )
                self.assertTrue(offer["any_topic"])
                report_word = "kill" if tier == "lower" else "killing"
                unstarted = next(
                    row
                    for row in offers
                    if row["npc"] == offer["npc"]
                    and row["keywords"] == [report_word]
                    and row["topic"] == 1
                    and row["storage"][0]["minimum"] == 0
                )
                self.assertEqual(
                    unstarted["reply"], ["You have not started that mission."]
                )
                self.assertEqual(unstarted["next_topic"], 0)
                self.assertLess(offers.index(unstarted), offers.index(offer))
                for row in (offer, callback):
                    self.assertEqual(row["minimum_level"], minimum)
                    self.assertEqual(row.get("maximum_level"), maximum)

    def test_spike_report_feedback_precedes_switchable_commission_offers(self):
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        for word, last_active in [
            ("delivery", 4),
            ("temperature", 1),
            ("tracking", 3),
            ("release", 1),
            ("nests", 8),
        ]:
            with self.subTest(word=word):
                rows = [
                    row
                    for row in offers
                    if word in row["keywords"]
                    and any(
                        "quest-progress/spike/" in gate["track"]
                        for gate in row["storage"]
                    )
                ]
                unstarted, incomplete, request, active = rows
                if word == "delivery":
                    for row in (unstarted, incomplete):
                        self.assertEqual(row["keywords"], ["delivery"])
                    for row in (request, active):
                        self.assertIn("deliver", row["keywords"])
                self.assertTrue(active["any_topic"])
                self.assertEqual(
                    active["reply"], ["You have already started that mission."]
                )
                for row, minimum, maximum in [
                    (unstarted, 0, 0),
                    (incomplete, 1, last_active),
                ]:
                    self.assertEqual((row["topic"], row["next_topic"]), (1, 0))
                    (gate,) = row["storage"]
                    self.assertEqual(
                        (gate["minimum"], gate["maximum"]), (minimum, maximum)
                    )
                    self.assertTrue(row["reply"])
                self.assertTrue(request["any_topic"])
                self.assertIn(
                    str(request["minimum_level"]), request["failure_reply"][0]
                )

    def test_royal_costume_completes_only_after_crown_exchange(self):
        rows = {row["key"].split("/")[-1]: row for row in self.callbacks["callbacks"]}
        for name, before, after in [("base", -1, 1), ("shield", 1, 2), ("crown", 2, 3)]:
            row = rows["l4-royal-costume-" + name]
            with self.subTest(exchange=name):
                self.assertEqual(row.get("completes", False), name == "crown")
                self.assertEqual(row["storage"][0]["minimum"], before)
                self.assertEqual(row["storage"][0]["set"], after)

    def test_literal_reward_text_is_bounded_and_leaf_only(self):
        document = copy.deepcopy(self.callbacks)
        reward = {
            "item": "oteryn:item.tibia.i2814",
            "count": 1,
            "contents": [],
            "text": "Literal café.\n",
        }
        document["callbacks"][0]["give"] = reward
        q.validate_callbacks(document)
        for body in ["x" * 4000, "é" * 3998]:
            reward["text"] = body
            q.validate_callbacks(document)
        for body in ["", "bad\0text", "x" * 4001, "é" * 4000]:
            reward["text"] = body
            with (
                self.subTest(body_length=len(body)),
                self.assertRaises((ValidationError, ValueError)),
            ):
                q.validate_callbacks(document)
        reward["text"] = "Text"
        reward["count"] = 2
        with self.assertRaises(ValidationError):
            q.validate_callbacks(document)
        reward["count"] = 1
        reward["contents"] = [{"item": "oteryn:item.tibia.i3031", "count": 1}]
        with self.assertRaises(ValidationError):
            q.validate_callbacks(document)

    def test_full_source_outfit_population_and_item_acquisition_bindings(self):
        doc = self.author["document"]
        outfits = {r["key"]: r for r in doc["outfits"]}
        mappings = {r["grant_key"]: r for r in doc["grant_mappings"]}
        nx5 = json.loads(
            (
                q.ROOT / "tools/content-schema/cosmetics-authoring/nx5-authoring.json"
            ).read_bytes()
        )["document"]
        self.assertEqual(len(outfits), 137 + len(nx5["outfits"]))
        for row in nx5["outfits"]:
            self.assertEqual(outfits[row["key"]], row)
        packet = json.loads(
            self.outputs[
                "tools/content-schema/native-gameplay/item-cosmetic-actions-native.json"
            ]
        )
        # q115 train 2 adds item mounts 238 (item 50062) and 251 (item 54651); 212 before.
        self.assertEqual(len(packet["grants"]), 214)
        for grant in packet["grants"]:
            mapping = mappings[grant["key"]]
            self.assertEqual(mapping["compatible_provenance"], [packet["provenance"]])
            if grant["kind"] == "mount":
                continue
            outfit = outfits[mapping["target"]["outfit_key"]]
            self.assertEqual(
                sorted([outfit["female"]["id"], outfit["male"]["id"]]),
                grant["look_types"],
            )
            if grant["kind"] == "addon":
                self.assertEqual(mapping["target"]["addon"], grant["addon"])
        source_admissions = doc["item_acquisitions"]
        self.assertEqual(len(source_admissions), 1)
        self.assertEqual(source_admissions[0]["item_key"], "oteryn:item.tibia.i6579")
        self.assertEqual(
            source_admissions[0]["catalogue_sha256"],
            q.sha(
                self.outputs[
                    "tools/content-schema/native-gameplay/item-cosmetic-actions-native.json"
                ]
            ),
        )
        self.assertEqual(
            source_admissions[0]["donor"],
            next(r["donor"] for r in packet["rules"] if r["item_id"] == 6579),
        )
        admission = packet["native_admission"]
        self.assertEqual(len(admission["corrections"]), 8)
        self.assertEqual(
            {r["family"] for r in admission["corrections"]},
            {"Dream Warden", "Glooth Engineer", "Wedding", "Jungle Explorer"},
        )
        capture = (
            q.ROOT / "tools/content-schema/native-gameplay/item-cosmetic-actions.json"
        ).read_bytes()
        self.assertEqual(admission["source_packet_sha256"], q.sha(capture))
        original = json.loads(capture)
        # q115 train 2 binds 50062 and 54651 (Crystal 201189f mounts.xml:267, 280).
        additions = [
            21897,
            37397,
            40578,
            44753,
            44754,
            48424,
            48514,
            48515,
            50062,
            50063,
            54651,
        ]
        self.assertEqual(
            [r["item_id"] for r in packet["rules"]],
            sorted([r["item_id"] for r in original["rules"]] + additions),
        )
        self.assertEqual(sum(r["item_id"] == 21897 for r in packet["rules"]), 1)
        old = next(r for r in original["rules"] if r["mode"] == "random_outfit")
        native = next(r for r in packet["rules"] if r["mode"] == "random_outfit")
        self.assertEqual(len(native["choices"]), len(old["choices"]))
        wedding = [
            r for r in native["choices"] if "Wedding outfit" in r.get("feedback", "")
        ]
        self.assertEqual(len(wedding), 2)
        self.assertTrue(
            all(
                r["grants"] == ["oteryn:item-grant.outfit.328-329.base"]
                for r in wedding
            )
        )
        jungle = outfits["oteryn:outfit.jungle_explorer"]
        self.assertEqual((jungle["female"]["id"], jungle["male"]["id"]), (620, 621))
        self.assertFalse(jungle["starter_female"] or jungle["starter_male"])
        self.assertTrue(jungle["premium"])

    def test_task_board_mount_offers_bind_exact_admitted_looks(self):
        doc = self.author["document"]
        mounts = {row["key"]: row["look"]["id"] for row in doc["mounts"]}
        grants = {row["grant_key"]: row for row in doc["grant_mappings"]}
        for offer, look in [(6, 1908), (7, 1909), (8, 1910), (9, 1281)]:
            with self.subTest(offer=offer):
                row = grants[f"oteryn:taskboard/shop/offer-{offer}"]
                self.assertEqual(row["compatible_provenance"], ["task-board-shop-v1"])
                self.assertEqual(row["target"]["kind"], "Mount")
                self.assertEqual(mounts[row["target"]["mount_key"]], look)

    def test_pegasus_feather_is_a_direct_mount_source(self):
        packet = json.loads(
            self.outputs[
                "tools/content-schema/native-gameplay/item-cosmetic-actions-native.json"
            ]
        )
        rule = next(row for row in packet["rules"] if row["item_id"] == 48424)
        self.assertEqual(rule["mode"], "direct")
        self.assertFalse(rule["premium"])
        (choice,) = rule["choices"]
        self.assertEqual(choice["grants"], ["oteryn:item-grant.mount.227"])
        self.assertEqual(
            choice["achievements"], ["oteryn:achievement/i_wanna_fly_away"]
        )

    def test_complete_glider_recipe_preserves_every_source_taming_row(self):
        original = json.loads((q.ROOT / "content/cosmetics/taming.json").read_bytes())
        native = json.loads(self.outputs["content/cosmetics/taming-native.json"])
        self.assertEqual(len(original), 51)
        self.assertEqual(len(native), 51)
        others = lambda rows: [
            r
            for r in rows
            if r["item_key"]
            not in {"oteryn:item.tibia.i21897", "oteryn:item.tibia.i37397"}
        ]
        self.assertEqual(others(native), others(original))
        expected = copy.deepcopy(
            next(r for r in original if r["item_key"] == "oteryn:item.tibia.i21897")
        )
        expected["required_items"] = [
            f"oteryn:item.tibia.i{item}"
            for item in [21897, 21898, 21899, 21901, 21902, 21905, 21906]
        ]
        self.assertEqual(
            next(r for r in native if r["item_key"] == "oteryn:item.tibia.i21897"),
            expected,
        )
        packet = json.loads(
            self.outputs[
                "tools/content-schema/native-gameplay/item-cosmetic-actions-native.json"
            ]
        )
        rule = next(r for r in packet["rules"] if r["item_id"] == 21897)
        self.assertEqual(rule["mode"], "pieces")
        self.assertEqual(
            rule["required_items"], [21897, 21898, 21899, 21901, 21902, 21905, 21906]
        )
        self.assertFalse(rule["premium"])
        physical = json.loads(
            self.outputs["content/items/definitions/spell-native-profiles.json"]
        )
        policies = {
            r["production_definition"]["production_key"]: r for r in physical["records"]
        }
        for item in [21897, 21898, 21899, 21901, 21902, 21905, 21906]:
            policy = policies[f"oteryn:item.tibia.i{item}"]
            self.assertTrue(policy["admission"]["materializable"])
            self.assertEqual(
                policy["admission"]["legal_destinations"],
                ["CharacterInventory", "Ground"],
            )
            self.assertNotEqual(policy["admission"]["stack_class"], "Unknown")

        self.assertEqual(rule["choices"][0]["grants"], ["oteryn:item-grant.mount.71"])
        self.assertEqual(
            rule["choices"][0]["cues"],
            [{"binding": "canary.appearance:effect/magic_green", "effect_id": 15}],
        )
        grant = next(
            r for r in packet["grants"] if r["key"] == "oteryn:item-grant.mount.71"
        )
        mappings = {
            r["grant_key"]: r for r in self.author["document"]["grant_mappings"]
        }
        self.assertEqual(grant["mount_id"], 71)
        self.assertEqual(
            mappings[grant["key"]]["target"],
            {"kind": "Mount", "mount_key": "oteryn:content.mount.glooth_glider"},
        )

    def test_stock_mounts_bind_every_taming_and_item_acquisition(self):
        doc = self.author["document"]
        mounts = {row["key"]: row for row in doc["mounts"]}
        mappings = {row["grant_key"]: row for row in doc["grant_mappings"]}
        self.assertEqual(len(mounts), 255)  # 252 donor mounts and three Store additions
        self.assertEqual(mounts["oteryn:content.mount.flame_bear"]["look"]["id"], 1919)
        self.assertEqual(mounts["oteryn:content.mount.guardian_lion"]["look"]["id"], 1935)
        krakoloss = "oteryn:content.mount.krakoloss"
        self.assertEqual(mappings[krakoloss + "/quest-grant"]["target"]["mount_key"], krakoloss)
        self.assertEqual(mounts["oteryn:content.mount.djinntaur"]["look"]["id"], 1978)
        taming = json.loads((q.ROOT / "content/cosmetics/taming.json").read_bytes())
        for rule in taming:
            self.assertIn(rule["mount_key"], mounts)
            self.assertEqual(
                mappings[rule["grant_key"]],
                {
                    "grant_key": rule["grant_key"],
                    "target": {"kind": "Mount", "mount_key": rule["mount_key"]},
                    "compatible_provenance": ["mount-taming-v1"],
                },
            )
        packet = json.loads(
            (
                q.ROOT
                / "tools/content-schema/native-gameplay/item-cosmetic-actions.json"
            ).read_bytes()
        )
        for grant in packet["grants"]:
            if grant["kind"] == "mount":
                mapping = mappings[grant["key"]]
                self.assertEqual(
                    mounts[mapping["target"]["mount_key"]]["look"]["id"],
                    grant["look_type"],
                )
                self.assertEqual(
                    mapping["compatible_provenance"], [packet["provenance"]]
                )
        self.assertEqual(
            mounts["oteryn:content.mount.wind_up_loco"]["look"]["id"], 1459
        )

    def test_endgame_native_bits_and_completed_parent_contract(self):
        self.assertEqual(len(self.l13_callbacks["callbacks"]), 7)
        rows = {c["key"].rsplit("/", 1)[-1]: c for c in self.l13_callbacks["callbacks"]}
        for family, items, bits in [
            ("revenant", [34075, 34076], [2, 1]),
            ("decaying_defender", [43899, 43900], [1, 2]),
        ]:
            for index, stage in enumerate(["first", "second"]):
                row = rows[f"l13-{family}-{stage}"]
                self.assertEqual(
                    row["take"],
                    [{"item": f"oteryn:item.tibia.i{items[index]}", "count": 1}],
                )
                self.assertEqual(row["outfit"]["addons"], bits[index])
                self.assertEqual(row["requires_outfits"], ["oteryn:outfit." + family])
        for stage in ["base", "first", "second"]:
            self.assertNotIn("minimum_level", rows["l13-rift-" + stage])
        base = rows["l13-rift-base"]
        self.assertEqual(
            base["requires_completed_quests"],
            ["oteryn:quest.ferumbras_ascension_quest"],
        )
        for parents in [
            [base["quest"]],
            ["oteryn:quest.INVALID"],
            ["oteryn:quest.parent"] * 2,
            [f"oteryn:quest.parent_{i}" for i in range(9)],
        ]:
            bad = copy.deepcopy(self.l13_callbacks)
            next(c for c in bad["callbacks"] if c["key"] == base["key"])[
                "requires_completed_quests"
            ] = parents
            with self.assertRaises((ValueError, ValidationError)):
                q.validate_callbacks(bad)

    def test_atomic_primary_storage_capacity_is_sixteen(self):
        document = copy.deepcopy(self.callbacks)
        document.pop("tracks", None)
        row = document["callbacks"][0]
        row.pop("participants", None)
        row.pop("state_ops", None)
        row["storage"] = [
            {
                "track": f"oteryn:quest-progress/atomic/{i}",
                "minimum": 0,
                "maximum": 0,
                "set": 1,
            }
            for i in range(16)
        ]
        document["callbacks"] = [row]
        q.validate_callbacks(document)
        row["storage"].append(
            {
                "track": "oteryn:quest-progress/atomic/16",
                "minimum": 0,
                "maximum": 0,
                "set": 1,
            }
        )
        with self.assertRaises((ValueError, ValidationError)):
            q.validate_callbacks(document)

    def test_native_trial_bindings_require_full_goals_and_one_shot_grants(self):
        callbacks = self.callbacks["callbacks"] + self.classic["callbacks"]
        rows = {c["key"].split("/")[-1]: c for c in callbacks}
        for label, goals in [("dragon-slayer", [20, 20]), ("fire-fighter", [10])]:
            start = rows[f"l12-{label}-start"]
            base = rows[f"l12-{label}-base"]
            self.assertEqual(start["storage"][0]["minimum"], 0)
            self.assertEqual(start["storage"][0]["set"], 1)
            self.assertEqual([s["minimum"] for s in base["storage"][1:]], goals)
            self.assertEqual(base["storage"][0]["set"], 2)
            self.assertTrue(base["requires_premium"])
            self.assertEqual(base["forbids_outfits"], [base["outfit"]["outfit"]])
        choices = [
            rows[f"l12-cave-explorer-{stage}"] for stage in ["base", "first", "second"]
        ]
        self.assertEqual([row["fee"]["gold"] for row in choices], [1000, 2000, 3000])
        self.assertEqual([row["minimum_level"] for row in choices], [25, 50, 80])
        for row in choices:
            debit = row["participants"][0]["state_ops"][0]
            self.assertEqual(debit["from"]["minimum"], 100)
            # Fame is a requirement of the outfit; only the gold is spent.
            self.assertEqual(debit["effect"]["value"], 0)
        for tier, level, experience in [
            ("upper", 25, 1000),
            ("middle", 50, 2000),
            ("lower", 80, 3500),
        ]:
            accept = rows[f"l12-spike-{tier}-accept"]
            report = rows[f"l12-spike-{tier}-report"]
            self.assertEqual(accept["minimum_level"], level)
            self.assertEqual(accept["state_ops"][0]["from"]["seconds"], 72001)
            self.assertEqual(report["experience"], experience)
            self.assertEqual(report["storage"][1]["minimum"], 7)
            self.assertEqual(report["state_ops"][1]["effect"]["value"], 1)
        appearance = json.loads(q.build()["content/cosmetics/outfits/authoring.json"])[
            "document"
        ]
        dragon = next(
            o
            for o in appearance["outfits"]
            if o["key"] == "oteryn:outfit.dragon_slayer"
        )
        self.assertEqual((dragon["female"]["id"], dragon["male"]["id"]), (1289, 1288))
        self.assertTrue(
            any(
                m["grant_key"] == "oteryn:outfit.dragon_slayer/quest-grant/0"
                for m in appearance["grant_mappings"]
            )
        )

    @classmethod
    def setUpClass(cls):
        cls.outputs = q.build()
        cls.callbacks = json.loads(
            cls.outputs["content/quests/shared-reward-callbacks.json"]
        )
        cls.classic = json.loads(
            cls.outputs["content/quests/npc-callbacks/classic-quest-rewards.json"]
        )
        cls.outfit_completions = json.loads(
            cls.outputs["content/quests/npc-callbacks/outfit-completions.json"]
        )["callbacks"]
        cls.l13_callbacks = json.loads(
            cls.outputs["content/quests/npc-callbacks/l13-outfits.json"]
        )
        cls.author = json.loads(cls.outputs["content/cosmetics/outfits/authoring.json"])
        cls.schema = json.loads(
            (
                q.ROOT
                / "tools/content-schema/quest-authoring/shared-reward-callbacks.schema.json"
            ).read_text()
        )

    def test_l11_levels_one_shot_bases_and_selected_desks(self):
        rows = {c["key"].rsplit("/", 1)[-1]: c for c in self.callbacks["callbacks"]}
        for label, level in [
            ("dream-warrior", 250),
            ("dream-warrior-undal", 250),
            ("issavi", 250),
        ]:
            for stage in ["base", "first", "second"]:
                row = rows[f"l11-{label}-{stage}"]
                self.assertEqual(row["minimum_level"], level)
                self.assertTrue(row["requires_premium"])
            row = rows[f"l11-{label}-base"]
            self.assertEqual(row["storage"], [])
            self.assertEqual(row["forbids_outfits"], [row["outfit"]["outfit"]])
        self.assertEqual(rows["l11-issavi-second"]["requires_addons"][0]["addons"], 1)
        for label, npc in [
            ("dream-warrior", "vanys"),
            ("dream-warrior-undal", "undal"),
        ]:
            for stage, bit, item, count in [
                ("first", 1, 30169, 5),
                ("second", 2, 30168, 1),
            ]:
                row = rows[f"l11-{label}-{stage}"]
                self.assertEqual(row["npc"], f"oteryn:npc.{npc}")
                self.assertEqual(
                    row["take"],
                    [{"item": f"oteryn:item.tibia.i{item}", "count": count}],
                )
                self.assertEqual(row.get("requires_addons", []), [])
                self.assertEqual(
                    row["requires_outfits"], ["oteryn:outfit.dream_warrior"]
                )
                self.assertEqual(
                    row["forbids_addons"],
                    [{"outfit": "oteryn:outfit.dream_warrior", "addons": bit}],
                )
                self.assertEqual(
                    row["achievement_progress"],
                    [{"key": "oteryn:achievement/dream_warrior", "target": 2}],
                )
        for field, value in [
            ("minimum_level", 0),
            ("forbids_outfits", []),
            ("forbids_outfits", ["oteryn:outfit.knight"]),
        ]:
            bad = copy.deepcopy(self.callbacks)
            next(
                c
                for c in bad["callbacks"]
                if c["key"] == "oteryn:quest-reward/l11-dream-warrior-base"
            )[field] = value
            with self.assertRaises((ValueError, ValidationError)):
                q.validate_callbacks(bad)

    def test_makeshift_tokens_belong_to_native_item_use(self):
        tokens = {27655, 27656, 27657}
        item_keys = {f"oteryn:item.tibia.i{item}" for item in tokens}
        conflicts = [
            row["key"]
            for row in self.callbacks["callbacks"]
            if row.get("carried_item") in item_keys
            or (
                row["quest"] == "oteryn:quest.makeshift_warrior_outfits_quest"
                and row["key"] != "oteryn:quest-reward/l11-makeshift-reconcile"
            )
        ]
        self.assertEqual(conflicts, [])
        reconcile = next(
            row
            for row in self.callbacks["callbacks"]
            if row["key"] == "oteryn:quest-reward/l11-makeshift-reconcile"
        )
        self.assertTrue(reconcile["completes"])
        self.assertEqual(reconcile["take"], [])
        self.assertIsNone(reconcile["outfit"])
        self.assertIsNone(reconcile["achievement"])
        self.assertEqual(
            reconcile["requires_addons"],
            [{"outfit": "oteryn:outfit.makeshift_warrior", "addons": 3}],
        )
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        self.assertEqual(
            [
                row
                for row in offers
                if row["npc"] == "oteryn:npc.gnomadness"
                and "salvage" in row["keywords"]
            ],
            [],
        )
        item_rules = json.loads(
            self.outputs[
                "tools/content-schema/native-gameplay/item-cosmetic-actions-native.json"
            ]
        )["rules"]
        self.assertCountEqual(
            [row["item_id"] for row in item_rules if row["item_id"] in tokens], tokens
        )

    def test_dreamer_prompt_can_reopen_and_legacy_orders_keep_their_route(self):
        prefix = "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/"
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        (prompt,) = [
            offer
            for offer in offers
            if offer["npc"] == "oteryn:npc.the_dream_master"
            and offer["keywords"] == ["advancement", "demonic essence"]
        ]
        self.assertEqual((prompt["topic"], prompt["next_topic"]), (0, 3))
        self.assertEqual(prompt["storage"], [])
        self.assertCountEqual(
            prompt["requires"],
            [
                {"track": prefix + stage, "minimum": value, "maximum": value}
                for stage, value in [("s1", 1), ("s6", 1), ("s7", 0)]
            ]
            + [
                {
                    "track": f"oteryn:quest-progress/quest/u7_9/{order}_outfits/outfits",
                    "minimum": 0,
                    "maximum": 0,
                }
                for order in ("brotherhood", "nightmare")
            ],
        )
        order_quests = {
            "oteryn:quest.brotherhood_outfits_quest",
            "oteryn:quest.nightmare_outfits_quest",
        }
        order_callbacks = [
            row for row in self.callbacks["callbacks"] if row["quest"] in order_quests
        ]
        classic_callbacks = json.loads(
            self.outputs["content/quests/npc-callbacks/classic-quest-rewards.json"]
        )["callbacks"]
        (legacy_pledge,) = [
            row for row in order_callbacks if row["key"].endswith("/l10-nightmare-join")
        ]
        (reported_pledge,) = [
            row
            for row in classic_callbacks
            if row["key"].endswith("/l10-nightmare-join-after-report")
        ]
        legacy_route = [{"track": prefix + "s1", "minimum": 0, "maximum": 0}]
        reported_route = [
            {"track": prefix + stage, "minimum": 1, "maximum": 1}
            for stage in ("s1", "s7")
        ]

        def route_requirements(row):
            return [
                rule
                for rule in row.get("requires", [])
                if rule["track"] in {prefix + "s1", prefix + "s7"}
            ]

        self.assertCountEqual(route_requirements(legacy_pledge), legacy_route)
        self.assertCountEqual(route_requirements(reported_pledge), reported_route)
        self.assertEqual(legacy_pledge["give"]["item"], "oteryn:item.tibia.i768")
        self.assertIsNone(reported_pledge["give"])
        order_offers = [
            row
            for row in offers
            if row["npc"]
            in {"oteryn:npc.the_bone_master", "oteryn:npc.the_dream_master"}
            and row != prompt
        ]
        pledge_offers = [
            row
            for row in order_offers
            if row["npc"] == "oteryn:npc.the_dream_master"
            and (row["keywords"], row["topic"], row["next_topic"])
            in [(["join"], 0, 1), (["yes"], 1, 2)]
        ]
        self.assertCountEqual(
            [route_requirements(row) for row in pledge_offers],
            [legacy_route, reported_route] * 2,
        )
        ranks = [row for row in order_callbacks if not row["key"].endswith("-join")]
        rank_offers = [row for row in order_offers if row not in pledge_offers]
        self.assertTrue(ranks)
        self.assertTrue(rank_offers)
        for row in ranks + rank_offers:
            self.assertEqual(route_requirements(row), [])

    def test_brotherhood_pledge_preserves_the_report_document(self):
        track = "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/"
        classic = json.loads(
            self.outputs["content/quests/npc-callbacks/classic-quest-rewards.json"]
        )["callbacks"]
        pledges = {
            row["key"].rsplit("/", 1)[-1]: row
            for row in self.callbacks["callbacks"] + classic
            if "/l10-brotherhood-join" in row["key"]
        }
        legacy = pledges["l10-brotherhood-join"]
        self.assertIn(
            {"track": track + "s1", "minimum": 0, "maximum": 0}, legacy["requires"]
        )
        reported = pledges["l10-brotherhood-join-after-report"]
        for stage in ("s1", "s7"):
            self.assertIn(
                {"track": track + stage, "minimum": 1, "maximum": 1},
                reported["requires"],
            )
        self.assertIsNone(reported["give"])
        for field in ("storage", "participants", "achievement", "requires_premium"):
            self.assertEqual(reported[field], legacy[field])

    def test_l10_distinct_order_documents_and_exact_carried_binding(self):
        rows = {c["key"].rsplit("/", 1)[-1]: c for c in self.callbacks["callbacks"]}
        for family in ["brotherhood", "nightmare"]:
            for stage, item, price in [
                ("join", 768, 0),
                ("officer", 769, 500),
                ("leader", 770, 1000),
            ]:
                row = rows[f"l10-{family}-{stage}"]
                self.assertEqual(row["give"]["item"], f"oteryn:item.tibia.i{item}")
                self.assertEqual(
                    row["take"],
                    []
                    if price == 0
                    else [{"item": "oteryn:item.tibia.i6499", "count": price}],
                )
                self.assertEqual(
                    row["storage"][0]["set"],
                    {"join": 1, "officer": 2, "leader": 3}[stage],
                )
            for stage, item, bit in [
                ("follower", 768, 0),
                ("officer", 769, 1),
                ("leader", 770, 2),
            ]:
                row = rows[f"l10-{family}-use-{stage}"]
                self.assertEqual(row["carried_item"], f"oteryn:item.tibia.i{item}")
                self.assertEqual(
                    row["take"], [{"item": row["carried_item"], "count": 1}]
                )
                self.assertEqual(
                    row["outfit"], {"outfit": "oteryn:outfit." + family, "addons": bit}
                )
                self.assertTrue(row["requires_premium"])
                self.assertEqual(
                    row["forbids_outfits"] if bit == 0 else row["requires_outfits"],
                    ["oteryn:outfit." + family],
                )
        leader = rows["l10-nightmare-leader"]
        self.assertEqual(
            leader["give"]["additional"],
            [{"item": "oteryn:item.tibia.i6390", "count": 1}],
        )
        nightmare = "oteryn:quest-progress/quest/u7_9/nightmare_outfits/"
        for family in ("nightmare", "brotherhood"):
            (permit,) = rows[f"l10-{family}-join"]["participants"]
            self.assertEqual(permit["quest"], "oteryn:quest.dreamer_s_challenge_quest")
            self.assertEqual(
                {row["track"]: row["set"] for row in permit["storage"]},
                {nightmare + "knightwatch_tower_door": 1},
            )
        protector = rows["l10-nightmare-lord-protector"]
        self.assertEqual(
            protector["take"], [{"item": "oteryn:item.tibia.i6499", "count": 1500}]
        )
        self.assertEqual(protector["achievement"], "oteryn:achievement/lord_protector")
        self.assertEqual(
            {row["track"]: row["set"] for row in protector["storage"]}[
                nightmare + "door"
            ],
            1,
        )
        for field, value in [
            ("carried_item", "oteryn:item.tibia.i769"),
            ("take", []),
            ("give", {"item": "oteryn:item.tibia.i768", "count": 1, "contents": []}),
        ]:
            bad = copy.deepcopy(self.callbacks)
            next(
                c
                for c in bad["callbacks"]
                if c["key"] == "oteryn:quest-reward/l10-brotherhood-use-follower"
            )[field] = value
            with self.assertRaises((ValueError, ValidationError)):
                q.validate_callbacks(bad)

    def test_l10_golden_source_prices_and_order(self):
        rows = {c["key"].rsplit("/", 1)[-1]: c for c in self.callbacks["callbacks"]}
        source = q.donor_inputs()[q.GOLDEN_NPC_SOURCE]
        prices = q.golden_source_prices(source)
        self.assertEqual(prices, [500_000_000, 250_000_000, 250_000_000])
        for bit, (suffix, after) in enumerate(
            [("base", 1), ("boots", 2), ("helmet", 4)]
        ):
            row = rows["l10-golden-" + suffix]
            self.assertEqual(row["fee"], {"gold": prices[bit], "include_bank": True})
            self.assertEqual(
                row["outfit"], {"outfit": "oteryn:outfit.golden", "addons": bit}
            )
            self.assertEqual(
                [(r["minimum"], r["maximum"], r["set"]) for r in row["storage"]],
                [(bit, bit, after)],
            )
            self.assertFalse(row.get("requires_premium", False))

    def test_l9_repeatable_source_trades_and_canonical_item_grants(self):
        rows = {c["key"].rsplit("/", 1)[-1]: c for c in self.callbacks["callbacks"]}
        trade = rows["l9-afflicted-pouch"]
        self.assertEqual(trade["storage"], [])
        self.assertEqual(
            trade["take"], [{"item": "oteryn:item.tibia.i12517", "count": 1}]
        )
        self.assertEqual(trade["give"]["item"], "oteryn:item.tibia.i12413")
        self.assertEqual(
            trade["achievement_progress"],
            [{"key": "oteryn:achievement/doctor_doctor", "target": 100}],
        )
        for field, value in [
            ("take", []),
            ("give", None),
            (
                "achievement_progress",
                [{"key": "oteryn:achievement/doctor_doctor", "target": 0}],
            ),
        ]:
            invalid = copy.deepcopy(self.callbacks)
            next(c for c in invalid["callbacks"] if c["key"] == trade["key"])[field] = (
                value
            )
            with self.assertRaises((ValueError, ValidationError)):
                q.validate_callbacks(invalid)
        for family, looks in [
            ("afflicted", "430-431"),
            ("soil_guardian", "514-516"),
            ("crystal_warlord", "512-513"),
        ]:
            mappings = {
                r["grant_key"]: r for r in self.author["document"]["grant_mappings"]
            }
            for addon in (0, 1, 2):
                key = f"oteryn:item-grant.outfit.{looks}." + (
                    "base" if addon == 0 else f"addon{addon}"
                )
                self.assertEqual(
                    mappings[key]["target"],
                    {"kind": "Outfit", "outfit_key": "oteryn:outfit." + family}
                    if addon == 0
                    else {
                        "kind": "Addon",
                        "outfit_key": "oteryn:outfit." + family,
                        "addon": addon,
                    },
                )
                self.assertEqual(
                    mappings[key]["compatible_provenance"],
                    ["crystal-item-cosmetics-201189f-v1"],
                )

    def test_l8_source_targets_and_atomic_ten_wand_recipe(self):
        rows = {c["key"].rsplit("/", 1)[-1]: c for c in self.callbacks["callbacks"]}
        self.assertEqual(
            rows["l8-hunter-hat"]["outfits"],
            [
                {"outfit": "oteryn:outfit.hunter", "addons": 1, "sex": "male"},
                {"outfit": "oteryn:outfit.hunter", "addons": 2, "sex": "female"},
            ],
        )
        self.assertEqual(
            rows["l8-mage-male-wands"]["take"],
            [
                {"item": f"oteryn:item.tibia.i{i}", "count": 1}
                for i in (3065, 3066, 3067, 3069, 3070, 3071, 3072, 3073, 3074, 3075)
            ],
        )
        hat = rows["l8-mage-male-hat"]
        self.assertEqual(hat["storage"], [])
        self.assertTrue(hat["exact_take"])
        self.assertEqual(hat["creation_sex"], "male")
        self.assertEqual(
            hat["forbids_addons"],
            [{"outfit": "oteryn:outfit.mage", "addons": 2, "sex": "male"}],
        )
        invalid = copy.deepcopy(self.callbacks)
        next(c for c in invalid["callbacks"] if c["key"] == hat["key"])[
            "forbids_addons"
        ] = []
        with self.assertRaises(ValueError):
            q.validate_callbacks(invalid)
        for name in ("mask", "claw"):
            self.assertTrue(rows["l8-dream-warden-" + name]["requires_premium"])

    def test_norseman_reward_continues_with_next_shards_on_published_topic(self):
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        reward = callbacks["l5-norseman-first-reward"]
        second = callbacks["l5-norseman-second-shards"]
        phase = next(
            s["set"] for s in reward["storage"] if s["track"].endswith("/questline")
        )
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        reachable = [
            o
            for o in offers
            if o["npc"] == reward["npc"]
            and o["topic"] == reward["next_topic"]
            and "shard" in o["keywords"]
            and all(s["minimum"] <= phase <= s["maximum"] for s in o["storage"])
        ]
        self.assertEqual(
            len(reachable),
            1,
            "the next source delivery must be reachable without resetting the NPC conversation",
        )
        self.assertEqual(reachable[0]["next_topic"], second["topic"])
        self.assertTrue(
            all(s["minimum"] <= phase <= s["maximum"] for s in second["storage"])
        )

    def test_l7_source_paths_keep_complete_recipes_gifts_and_live_guards(self):
        rows = {c["key"].rsplit("/", 1)[-1]: c for c in self.callbacks["callbacks"]}
        for family, name, item, count in [
            ("knight", "fangs", 5893, 100),
            ("knight", "helmet", 5924, 1),
            ("knight", "sweat", 5885, 1),
            ("knight", "steel", 5887, 1),
            ("druid", "griffinclaw", 5937, 1),
            ("druid", "water", 5939, 1),
            ("druid", "dust", 5906, 100),
            ("druid", "chain", 5940, 1),
            ("assassin", "yarn", 5886, 10),
        ]:
            self.assertEqual(
                rows[f"l7-{family}-{name}"]["take"],
                [{"item": f"oteryn:item.tibia.i{item}", "count": count}],
            )
        for name, item in [("hat-start", 4867), ("water-start", 5938)]:
            self.assertEqual(
                rows["l7-druid-" + name]["give"],
                {"item": f"oteryn:item.tibia.i{item}", "count": 1, "contents": []},
            )
        for name, suffix in [
            ("l7-knight-fangs", "ramsays_helmet_door"),
            ("l7-druid-chain-start", "druid_amulet_door"),
        ]:
            assigned = next(
                e for e in rows[name]["storage"] if e["track"].endswith(suffix)
            )
            self.assertEqual(
                (assigned["minimum"], assigned["maximum"], assigned["set"]), (-1, 1, 1)
            )
            declaration = next(
                t for t in self.callbacks["tracks"] if t["key"] == assigned["track"]
            )
            self.assertEqual(
                (declaration["initial"], declaration["quest"]),
                (0, "oteryn:quest.outfit_and_addon_quests"),
            )
        self.assertEqual(
            rows["l7-knight-helmet-reward"]["state_ops"][0]["from"],
            {"kind": "elapsed_at_least", "seconds": 7201},
        )
        self.assertTrue(rows["l7-knight-helmet-start"]["requires_premium"])
        self.assertEqual(
            rows["knight-sword"]["forbids_addons"],
            [{"outfit": "oteryn:outfit.knight", "addons": 1}],
        )
        self.assertEqual(
            rows["l7-assassin-base-start"]["requires_actor_conditions"], ["drunk"]
        )
        for name in ("second-start", "second"):
            self.assertEqual(
                rows["l7-assassin-" + name]["requires_actor_conditions"], ["fire"]
            )
        for field, value in [
            ("requires_actor_conditions", ["fire", "fire"]),
            ("requires_actor_conditions", ["invented"]),
            ("forbids_addons", [{"outfit": "oteryn:outfit.knight", "addons": 0}]),
        ]:
            bad = copy.deepcopy(self.callbacks)
            bad["callbacks"][0][field] = value
            with self.assertRaises(ValidationError):
                q.validate_callbacks(bad)

    def test_beggar_preserves_source_costs_clocks_and_native_guards(self):
        rows = {c["key"].rsplit("/", 1)[-1]: c for c in self.callbacks["callbacks"]}
        for name, item, count in [
            ("cloth", 5913, 20),
            ("leather", 5878, 50),
            ("wings", 5894, 10),
            ("blossoms", 5921, 30),
            ("first-materials", 5883, 100),
            ("staff", 6107, 1),
        ]:
            self.assertEqual(
                rows["l6-beggar-" + name]["take"],
                [{"item": f"oteryn:item.tibia.i{item}", "count": count}],
            )
        self.assertEqual(
            rows["l6-beggar-base"]["state_ops"][0]["from"],
            {"kind": "elapsed_at_least", "seconds": 86401},
        )
        self.assertEqual(
            rows["l6-beggar-beard"]["state_ops"][0]["from"],
            {"kind": "elapsed_at_least", "seconds": 432000},
        )
        self.assertEqual(rows["l6-beggar-dress"]["creation_sex"], "female")
        self.assertEqual(rows["l6-beggar-beard"]["creation_sex"], "male")
        self.assertEqual(
            rows["l6-beggar-first-start"]["requires_outfits"], ["oteryn:outfit.beggar"]
        )
        for name in ("start", "base", "first-materials", "staff"):
            self.assertTrue(rows["l6-beggar-" + name]["requires_premium"])
        self.assertEqual(
            rows["l6-beggar-first-materials"]["fee"],
            {"gold": 20000, "include_bank": True},
        )
        for guard in ("requires_premium", "requires_outfits"):
            bad = copy.deepcopy(self.callbacks)
            bad["callbacks"][0][guard] = "untrusted"
            with self.assertRaises(ValidationError):
                q.validate_callbacks(bad)

    def test_citizen_rook_timer_and_shared_counter_are_explicit_source_operations(self):
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        start = callbacks["l6-citizen-rook-backpack-start"]
        self.assertEqual(
            start["participants"][0]["quest"], "oteryn:quest.outfit_and_addon_quests"
        )
        self.assertEqual(
            start["participants"][0]["state_ops"][0]["effect"],
            {"kind": "add", "value": 1},
        )
        material = callbacks["l6-citizen-rook-backpack-materials"]
        self.assertEqual(
            material["take"], [{"item": "oteryn:item.tibia.i5878", "count": 100}]
        )
        self.assertEqual(material["state_ops"][0]["effect"], {"kind": "set_now"})
        claim = callbacks["l6-citizen-rook-backpack"]
        self.assertEqual(
            claim["state_ops"][0]["from"], {"kind": "elapsed_at_least", "seconds": 7201}
        )
        self.assertEqual(
            callbacks["l6-citizen-rook-hat"]["take"],
            [
                {"item": "oteryn:item.tibia.i3374", "count": 1},
                {"item": "oteryn:item.tibia.i5902", "count": 50},
                {"item": "oteryn:item.tibia.i5890", "count": 100},
            ],
        )
        (declaration,) = (
            t
            for t in self.callbacks["tracks"]
            if t["key"] == "oteryn:quest-progress/outfit_quest/ref"
        )
        self.assertTrue(declaration["writable"])
        self.assertEqual(declaration["quest"], "oteryn:quest.outfit_and_addon_quests")
        altered = copy.deepcopy(self.callbacks)
        next(t for t in altered["tracks"] if t["key"] == declaration["key"])[
            "quest"
        ] = "oteryn:quest.citizen_outfits_quest_on_rook"
        with self.assertRaises(ValueError):
            q.validate_callbacks(altered)

    def test_oriental_source_costs_gender_and_foreign_door_owner(self):
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        for sex in ("female", "male"):
            start = callbacks["l5-oriental-" + sex + "-first-start"]
            self.assertEqual(start["creation_sex"], sex)
            self.assertEqual(
                start["participants"],
                [
                    {
                        "quest": "oteryn:quest.oriental_outfits_quest",
                        "storage": [
                            {
                                "track": "oteryn:quest-progress/quest/u7_8/oriental_outfits/oriental_door",
                                "minimum": 0,
                                "maximum": 1,
                                "set": 1,
                            }
                        ],
                    }
                ],
            )
            self.assertEqual(start["requires"][0]["minimum"], 35)
            for name, item, count in [
                ("comb", 5945, 1),
                ("ape-fur", 5883, 100),
                ("fish-fins", 5895, 100),
                ("wings", 5891, 2),
                ("blue-cloth", 5912, 100),
            ]:
                c = callbacks["l5-oriental-" + sex + "-" + name]
                self.assertEqual(
                    c["take"], [{"item": f"oteryn:item.tibia.i{item}", "count": count}]
                )
                self.assertEqual(c["creation_sex"], sex)

    def test_qengine_rewards_outputs_reproduce_and_validate(self):
        q.validate_callbacks(self.callbacks)
        world_callbacks = json.loads(self.outputs[spike_world.WORLD])["callbacks"]
        q.validate_callbacks(self.classic, world_callbacks)
        for path, raw in self.outputs.items():
            self.assertEqual((q.ROOT / path).read_bytes(), raw, path)

    def test_spike_transform_clock_requires_its_world_callback_owner(self):
        world_callbacks = json.loads(self.outputs[spike_world.WORLD])["callbacks"]
        track = "oteryn:quest-progress/spike/nests/transformed_at"
        self.assertIn(track, {row["key"] for row in self.classic["tracks"]})
        with self.assertRaisesRegex(ValueError, track):
            q.validate_callbacks(self.classic)
        read_only = [
            callback
            for callback in world_callbacks
            if not any(
                state["track"] == track and state["effect"]["kind"] == "set_now"
                for state in callback.get("state_ops", [])
            )
        ]
        with self.assertRaisesRegex(ValueError, track):
            q.validate_callbacks(self.classic, read_only)
        for callback in world_callbacks:
            if any(state["track"] == track for state in callback.get("state_ops", [])):
                callback["quest"] = "oteryn:quest.test"
        with self.assertRaisesRegex(ValueError, track):
            q.validate_callbacks(self.classic, world_callbacks)

    def test_quest_catalogue_pairs_both_sexes_and_explicit_addon_bits(self):
        outfits = {r["key"]: r for r in self.author["document"]["outfits"]}
        for name, looks in [
            ("nightmare", (269, 268)),
            ("nobleman", (140, 132)),
            ("norseman", (252, 251)),
            ("oriental", (150, 146)),
            ("pirate", (155, 151)),
            ("rascoohan", (1372, 1371)),
            ("revenant", (1323, 1322)),
            ("rift_warrior", (845, 846)),
            ("deepling", (464, 463)),
        ]:
            row = outfits["oteryn:outfit." + name]
            self.assertEqual((row["female"]["id"], row["male"]["id"]), looks)
            self.assertEqual(row["addon_count"], 2)
        mappings = self.author["document"]["grant_mappings"]
        for row in outfits.values():
            if not row["key"].startswith("oteryn:outfit."):
                continue
            for addon in range(row["addon_count"] + 1):
                self.assertEqual(
                    sum(
                        m["grant_key"] == f"{row['key']}/quest-grant/{addon}"
                        for m in mappings
                    ),
                    1,
                )

    def test_cosmetics_revision_matches_the_character_gameplay_content(self):
        gameplay = json.loads(self.outputs["content/spells.manifest.json"])
        self.assertEqual(
            self.author["document"]["content_revision"],
            gameplay["build_training"]["content_revision"],
        )

    def test_unknown_fields_and_invalid_masks_counts_are_rejected(self):
        validator = Draft202012Validator(self.schema)
        for field, value in [
            ("unknown", 1),
            ("outfit", {"outfit": "oteryn:outfit.pirate", "addons": 4}),
            ("take", [{"item": "oteryn:item.tibia.i139", "count": 0}]),
        ]:
            bad = copy.deepcopy(self.callbacks)
            bad["callbacks"][0][field] = value
            self.assertTrue(list(validator.iter_errors(bad)), field)

    def test_repeatable_or_duplicate_value_grants_are_rejected(self):
        for duplicate in (False, True):
            callback = copy.deepcopy(self.callbacks["callbacks"][0])
            bad = {"schema": 1, "callbacks": [callback]}
            if duplicate:
                bad["callbacks"].append(copy.deepcopy(callback))
            else:
                for storage in callback["storage"]:
                    storage["set"] = storage["minimum"]
            with self.assertRaisesRegex(
                ValueError, "invalid reward callback " + callback["key"]
            ):
                q.validate_callbacks(bad)

    def test_readonly_prerequisites_reject_overlap_duplicates_and_inverted_bounds(self):
        source = next(c for c in self.callbacks["callbacks"] if c.get("requires"))
        for mutation in ("overlap", "duplicate", "inverted"):
            bad = copy.deepcopy(self.callbacks)
            callback = next(c for c in bad["callbacks"] if c["key"] == source["key"])
            if mutation == "overlap":
                callback["requires"][0]["track"] = callback["storage"][0]["track"]
            elif mutation == "duplicate":
                callback["requires"].append(copy.deepcopy(callback["requires"][0]))
            else:
                callback["requires"][0]["maximum"] = (
                    callback["requires"][0]["minimum"] - 1
                )
            with self.assertRaises(ValueError, msg=mutation):
                q.validate_callbacks(bad)

    def test_declared_parent_track_is_readonly_used_and_has_valid_initial(self):
        for mutation in ("duplicate", "inverted", "unused", "written"):
            bad = copy.deepcopy(self.callbacks)
            track = next(t for t in bad["tracks"] if not t.get("writable"))
            if mutation == "duplicate":
                bad["tracks"].append(copy.deepcopy(track))
            elif mutation == "inverted":
                track["initial"] = track["max"] + 1
            elif mutation == "unused":
                track["key"] = "oteryn:unused"
            else:
                source = next(
                    c
                    for c in bad["callbacks"]
                    if any(r["track"] == track["key"] for r in c.get("requires", []))
                )
                other = next(
                    c
                    for c in bad["callbacks"]
                    if c["key"] != source["key"] and not c.get("requires")
                )
                other["storage"][0]["track"] = track["key"]
            with self.assertRaises(ValueError, msg=mutation):
                q.validate_callbacks(bad)

    def test_glooth_source_elif_awards_second_addon_first_at_six_votes(self):
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        low = callbacks["l3-glooth-engineer-first-low"]
        high = callbacks["l3-glooth-engineer-first-high"]
        second = callbacks["l3-glooth-engineer-second"]
        self.assertEqual(
            (low["requires"][1]["minimum"], low["requires"][1]["maximum"]), (3, 5)
        )
        self.assertEqual(high["requires"][-1]["track"].split("/")[-1], "addon2")
        self.assertEqual(
            (high["requires"][-1]["minimum"], high["requires"][-1]["maximum"]), (1, 1)
        )
        self.assertEqual(second["requires"][1]["minimum"], 6)
        self.assertEqual(second["outfit"]["addons"], 2)

    def test_monetary_source_price_disallows_zero_or_double_coin_consumption(self):
        source = next(
            c
            for c in self.callbacks["callbacks"]
            if c["key"] == "oteryn:quest-reward/l4-nobleman-first"
        )
        for mutation in ("zero", "double"):
            bad = copy.deepcopy(self.callbacks)
            callback = next(c for c in bad["callbacks"] if c["key"] == source["key"])
            if mutation == "zero":
                callback["fee"]["gold"] = 0
            else:
                callback["take"] = [{"item": "oteryn:item.tibia.i3043", "count": 15}]
            with self.assertRaises((ValueError, ValidationError)):
                q.validate_callbacks(bad)
        self.assertEqual(source["fee"], {"gold": 150000, "include_bank": False})

    def test_royal_costume_quest_admits_only_its_source_store_tag_exception(self):
        outfits = {r["key"]: r for r in self.author["document"]["outfits"]}
        royal = outfits["oteryn:outfit.royal_costume"]
        self.assertEqual(
            (royal["female"]["id"], royal["male"]["id"], royal["addon_count"]),
            (1456, 1457, 2),
        )
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        for name, silver, gold, bit in [
            ("base", 15000, 12500, 0),
            ("shield", 7500, 6250, 1),
            ("crown", 7500, 6250, 2),
        ]:
            c = callbacks["l4-royal-costume-" + name]
            self.assertEqual(
                c["take"],
                [
                    {"item": "oteryn:item.tibia.i22516", "count": silver},
                    {"item": "oteryn:item.tibia.i22721", "count": gold},
                ],
            )
            self.assertEqual(c["outfit"]["addons"], bit)
            self.assertEqual(c.get("present", []), [])

    def test_pirate_full_source_stages_retain_the_original_firebird_owner(self):
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        self.assertNotIn("l4-pirate-sabre", callbacks)
        self.assertEqual(callbacks["pirate-sabre"]["storage"][0]["minimum"], 4)
        for name, item, before, after in [
            ("eye-patches", 6098, 1, 2),
            ("peg-legs", 6126, 2, 3),
            ("hooks", 6097, 3, 4),
        ]:
            c = callbacks["l4-pirate-" + name]
            self.assertEqual(
                c["take"], [{"item": f"oteryn:item.tibia.i{item}", "count": 100}]
            )
            self.assertEqual(
                (c["storage"][0]["minimum"], c["storage"][0]["set"]), (before, after)
            )
            self.assertEqual(c["quest"], "oteryn:quest.outfit_and_addon_quests")
        self.assertEqual(
            [r["item"] for r in callbacks["l4-pirate-hat"]["take"]],
            [
                "oteryn:item.tibia.i6101",
                "oteryn:item.tibia.i6102",
                "oteryn:item.tibia.i6100",
                "oteryn:item.tibia.i6099",
            ],
        )

    def test_fibula_source_sales_keep_exact_paid_keys_and_repeat_guard(self):
        fibula = json.loads(self.outputs["content/quests/npc-callbacks/fibula.json"])
        sales = {
            c["key"].split("/")[-1]: c
            for c in fibula["callbacks"]
            if c["key"].split("/")[-1].startswith("fibula-key-")
        }
        self.assertEqual(set(sales), {"fibula-key-first", "fibula-key-repeat"})
        for name, sale in sales.items():
            self.assertEqual(sale["fee"], {"gold": 2000, "include_bank": True})
            self.assertEqual(
                sale["give"],
                {
                    "item": "oteryn:item.tibia.i2968",
                    "count": 1,
                    "contents": [],
                    "key_number": 3940,
                },
            )
            self.assertIn(
                "9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d", sale["sources"][0]
            )
            self.assertEqual(sale.get("repeatable", False), name.endswith("repeat"))
        repeat = sales["fibula-key-repeat"]
        self.assertTrue(all(s["preserve"] for s in repeat["storage"]))
        for field, value in [("fee", None), ("give", dict(repeat["give"], count=2))]:
            bad = copy.deepcopy(fibula)
            target = next(c for c in bad["callbacks"] if c["key"] == repeat["key"])
            if value is None:
                del target[field]
            else:
                target[field] = value
            with self.assertRaises(ValueError):
                q.validate_callbacks(bad)

    def test_simon_donations_and_numbered_key_share_the_fibula_rewards_owner(self):
        fibula = json.loads(self.outputs["content/quests/npc-callbacks/fibula.json"])
        sale = {
            c["key"].split("/")[-1]: c
            for c in fibula["callbacks"]
            if c["npc"] == "oteryn:npc.simon_the_beggar"
        }
        self.assertEqual(
            set(sale),
            {
                "fibula-simon-first-donation",
                "fibula-simon-second-donation",
                "fibula-simon-key",
                "fibula-simon-restart",
            },
        )
        for suffix, cost, topic in [
            ("first-donation", 100, 9),
            ("second-donation", 500, 10),
            ("key", 200, 11),
        ]:
            row = sale["fibula-simon-" + suffix]
            self.assertEqual(row["fee"], {"gold": cost, "include_bank": True})
            self.assertEqual((row["topic"], row["keywords"]), (topic, ["yes"]))
        key = sale["fibula-simon-key"]
        self.assertTrue(key["repeatable"])
        self.assertEqual(
            key["give"],
            {
                "item": "oteryn:item.tibia.i2968",
                "count": 1,
                "contents": [],
                "key_number": 3940,
            },
        )

    def test_fibula_terminal_requires_original_receipts_and_native_level_without_duplicate_loot(
        self,
    ):
        fibula = json.loads(self.outputs["content/quests/npc-callbacks/fibula.json"])
        (terminal,) = [
            c for c in fibula["callbacks"] if c["key"].endswith("/fibula-complete")
        ]
        self.assertTrue(terminal["completes"])
        self.assertEqual(terminal["minimum_level"], 50)
        self.assertEqual(
            set(terminal["required_claims"]),
            {f"oteryn:reward-claim.kv.deeperfibula{i}" for i in range(1, 6)}
            | {"oteryn:reward-claim.quest.key.id3980"},
        )
        self.assertIsNone(terminal["give"])
        self.assertNotIn("fee", terminal)
        self.assertTrue(
            any(
                s["track"].endswith("/cavern_kills")
                and s["minimum"] == s["maximum"] == 8
                and s["preserve"]
                for s in terminal["storage"]
            )
        )

    def test_prisoner_key_and_payment_have_one_published_owner(self):
        npc = "oteryn:npc.a_prisoner"
        quest = "oteryn:quest.mad_mage_room_quest"
        state = "oteryn:quest-progress/l6/mad-mage/prisoner"
        paths = (
            "content/quests/npc-callbacks/l6-stories.json",
            "content/quests/npc-callbacks/numbered-keys.json",
        )
        rows = []
        for path in paths:
            raw = self.outputs.get(path) or (q.ROOT / path).read_bytes()
            rows.extend(json.loads(raw)["callbacks"])
        exchanges = [
            row for row in rows if row.get("npc") == npc and row["quest"] == quest
        ]
        self.assertEqual(
            [(row["topic"], row["key"]) for row in exchanges],
            [
                (2, "oteryn:quest-reward/l6-mad-mage-prisoner-apples"),
                (5, "oteryn:quest-reward/l6-mad-mage-prisoner-key"),
            ],
        )
        payment, key = exchanges
        self.assertEqual(payment["counter"]["track"], state + "/payments")
        self.assertEqual(key["storage"][0]["track"], state)
        self.assertEqual(key["give"]["key_number"], 3666)
        shared_offers = json.loads(
            self.outputs["content/quests/shared-reward-offers.json"]
        )
        self.assertFalse(any(row.get("npc") == npc for row in shared_offers["offers"]))

    def test_token_exchange_refusals_clear_the_quote(self):
        exchange_shard = json.loads(self.outputs[q.token_exchanges.SHARD])
        vampire = json.loads((q.ROOT / q.token_exchanges.VAMPIRE_CALLBACKS).read_text())
        callbacks = (
            self.callbacks["callbacks"]
            + exchange_shard["callbacks"]
            + vampire["callbacks"]
        )
        exchanges = [
            callback
            for callback in callbacks
            if "-exchange-" in callback["key"]
            or "/vampire-hunter-rank-" in callback["key"]
        ]
        self.assertEqual(len(exchanges), 115)
        stale = [
            callback["key"]
            for callback in exchanges
            if callback.get("clear_topic_on_refusal") is not True
        ]
        self.assertEqual(stale, [])

    def test_token_exchange_keyword_matching_follows_the_donor(self):
        exchange_shard = json.loads(self.outputs[q.token_exchanges.SHARD])
        vampire = json.loads((q.ROOT / q.token_exchanges.VAMPIRE_CALLBACKS).read_text())
        callbacks = self.callbacks["callbacks"] + exchange_shard["callbacks"]
        for prefix, rows in (
            ("cledwyn", q.token_exchanges.CLEDWYN),
            ("gnomally", q.token_exchanges.GNOMALLY),
            ("jorge", q.token_exchanges.JORGE),
            ("ruprecht", q.token_exchanges.RUPRECHT),
        ):
            for _, _, _, output in rows:
                key = f"oteryn:quest-reward/{prefix}-exchange-{output}"
                callback = next(c for c in callbacks if c["key"] == key)
                with self.subTest(callback=key):
                    self.assertTrue(callback.get("msg_contains"))
        for callback in vampire["callbacks"]:
            with self.subTest(callback=callback["key"]):
                self.assertTrue(callback.get("msg_contains"))

        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        offers += json.loads(self.outputs[q.token_exchanges.VAMPIRE_OFFERS])["offers"]
        expected = {
            ("cledwyn", "enchant"),
            ("gnomally", "equipment"),
            ("gnomally", "minor"),
            ("gnomally", "major"),
            ("ruprecht", "offers"),
            ("storkus", "vampire lord token"),
        }
        migrated = [
            offer
            for offer in offers
            if (offer["npc"].removeprefix("oteryn:npc."), offer["keywords"][0])
            in expected
        ]
        self.assertEqual(len(migrated), 5 + len(vampire["callbacks"]))
        self.assertTrue(all(offer.get("msg_contains") for offer in migrated))

    def test_original_six_and_eight_l1_source_compositions_exist(self):
        merged = (
            self.callbacks["callbacks"]
            + self.classic["callbacks"]
            + self.outfit_completions
        )
        full_outfit = [c for c in merged if c["key"].endswith("-full-outfit")]
        self.assertEqual(len(full_outfit), 14)
        # The two Nobleman hat hand-ins that complete the first addon are included.
        self.assertEqual(len(self.outfit_completions), 20)
        battle_mage = json.loads(
            self.outputs["content/quests/npc-callbacks/battle-mage-completions.json"]
        )
        callbacks = [c for c in merged if c not in full_outfit]
        callbacks += self.l13_callbacks["callbacks"] + battle_mage["callbacks"]
        numbered_keys = json.loads(
            (
                q.ROOT / "tools/content-schema/quest-authoring/cwdoor-npc-keys.json"
            ).read_bytes()
        )["callbacks"]
        self.assertEqual(
            json.loads(self.outputs["content/quests/npc-callbacks/numbered-keys.json"])[
                "callbacks"
            ],
            numbered_keys,
        )
        self.assertEqual(
            {
                c["key"].split("/")[-1]
                for c in callbacks
                if not c["key"]
                .split("/")[-1]
                .startswith(
                    (
                        "l1-",
                        "l2-",
                        "l3-",
                        "l4-",
                        "l5-",
                        "l6-",
                        "l7-",
                        "l8-",
                        "l9-",
                        "l10-",
                        "l11-",
                        "l12-",
                        "l13-",
                        "m36-",
                        "qb-",
                        "dark-trails-",
                    )
                )
            },
            {
                "pirate-sabre",
                "knight-sword",
                "deepling-helmet",
                "hallowed-holy-water",
                "outfox-helmet",
                "sam-backpack",
                "between-the-lines-phillip-accept",
                "sven-start",
                "sven-honeycomb",
                "sven-mead-report",
                "sven-bear-report",
                "sven-mammoth-report",
                # q115 train 2: Ottokar's repeatable Swamp Fever medicine donation.
                "swamp-fever-donation",
                # The Issavi Wanted hunts: accept, both dialogue steps and the report.
                "kilmaresh-wanted-accept",
                "kilmaresh-wanted-petaris",
                "kilmaresh-wanted-ritual",
                "kilmaresh-wanted-report",
            },
        )
        completion_variants = {
            "l1-warmaster-crest-complete",
            "l1-warmaster-tribal-complete",
            "l1-wayfarer-cape-complete",
            "l1-wayfarer-hat-complete",
        }
        outfit_keys = {
            c["key"].rsplit("/", 1)[-1] for c in callbacks if c["outfit"] is not None
        }
        self.assertLessEqual(completion_variants, outfit_keys)
        self.assertEqual(sum(c["outfit"] is not None for c in callbacks), 115)
        # Gnomadness adds one reconciliation callback without an outfit grant.
        # The Nightmare pledge after the authored report has no outfit grant.
        self.assertEqual(sum(c["outfit"] is None for c in callbacks), 211)
        self.assertIn(
            "oteryn:quest-reward/l10-nightmare-join-after-report",
            {callback["key"] for callback in self.classic["callbacks"]},
        )
        self.assertTrue(
            any(
                len(c["take"]) > 1 and any(i["count"] == 100 for i in c["take"])
                for c in callbacks
            )
        )
        additional_sources = {
            "oteryn:quest-reward/l11-makeshift-reconcile": "owner:preserve-previously-earned-makeshift-addons",
            "oteryn:quest-reward/between-the-lines-phillip-accept": "tibia_fandom:108521:1206800:Pen and Sword/Inkwing",
            "oteryn:quest-reward/l10-brotherhood-dread-lord": "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
            "data-global/npc/the_bone_master.lua:78-80,123-128:sha256:"
            "65a6ff562c38b78383ad4e9a4ba13ede2e875cd07686955f7c7741308d8fe3b1",
            # q115 train 2: the Swamp Fever donation cites its WCONTRIB contract note.
            "oteryn:quest-reward/swamp-fever-donation": "docs/reference/WPKG-CONTRACT-NOTES.md"
            "#integrated-wcontrib-source-contract-notes",
        }
        spike_references = {
            **dict.fromkeys(
                ("nests-accept", "nests-report", "release-accept", "release-report"),
                "https://www.tibiawiki.com.br/wiki/Spike_Tasks",
            ),
            **dict.fromkeys(
                (
                    "temperature-accept",
                    "temperature-report",
                    "temperature-survey-1",
                    "tracking-accept",
                    "tracking-report",
                    "tracking-survey-1",
                    "tracking-survey-2",
                    "tracking-survey-3",
                ),
                "https://tibia.fandom.com/wiki/Spike_Tasks_Quest/Spoiler",
            ),
        }
        source_routes = (
            "l12-cave-explorer-",
            "l12-spike-",
            "sven-",
            "l2-battle-mage-report-",
        )
        library_handins = {
            "l2-battle-mage-book",
            "l2-battle-mage-book-complete",
            "l2-battle-mage-epaulettes",
            "l2-battle-mage-epaulettes-complete",
        }
        # Repaired from the current Crystal scripts of Ezebeth and Gnomally.
        repinned_rows = {
            "l3-glooth-engineer-base",
            "l9-crystal-warlord-base",
            "l9-crystal-warlord-first",
            "l9-gnomish-supply",
        }
        for callback in callbacks:
            if callback["key"] in additional_sources:
                self.assertEqual(
                    callback["sources"], [additional_sources[callback["key"]]]
                )
                continue
            key = callback["key"].rsplit("/", 1)[-1]
            if key.startswith("l12-spike-") and key[10:] in spike_references:
                self.assertEqual(callback["sources"][0], spike_references[key[10:]])
                continue
            if key.startswith("kilmaresh-wanted-"):
                self.assertEqual(
                    callback["sources"][0],
                    "https://tibia.fandom.com/wiki/Kilmaresh_Quest/Spoiler#Wanted",
                )
                continue
            if key in {
                "l12-cave-explorer-legacy-report",
                "l12-cave-explorer-legacy-addon-1",
                "l12-cave-explorer-legacy-addon-2",
            }:
                self.assertEqual(
                    callback["sources"][0],
                    "owner:chosen-trial:cave_explorer:fixed-native-creature-deaths:questpc3-engine-5e72a3f0b",
                )
                continue
            new_source = (
                key.startswith(source_routes)
                or key in library_handins
                or key in repinned_rows
            )
            revision = (
                "201189f871d23597b82caf88fd611454a2ddefb8" if new_source else q.PIN
            )
            sources = callback["sources"]
            if key in {"deepling-helmet", "m36-rock-steady-weapon"}:
                self.assertEqual(sources[0], "https://tibia.fandom.com/wiki/Spolium_Profundis")
                self.assertEqual(callback["achievement"], "oteryn:achievement/spolium_profundis")
                self.assertTrue(callback["achievement_requires_full_outfit"])
                self.assertEqual(callback["forbids_addons"], [callback["outfit"]])
                sources = sources[1:]
            self.assertTrue(sources[0].startswith(f"crystal:{revision}:"), key)

    def test_l1_handins_take_the_crest_and_keep_exclusive_sides(self):
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        for name, side, bit in [("sage", 1, 1), ("villain", 2, 2)]:
            c = callbacks["l1-yalaharian-" + name]
            achievement = "wisdom" if side == 1 else "power"
            self.assertEqual(
                c["achievement"], f"oteryn:achievement/yalahari_of_{achievement}"
            )
            # Palimuth takes the crest with the addon (Crystal 86818a4).
            self.assertEqual(
                c["take"], [{"item": "oteryn:item.tibia.i9041", "count": 1}]
            )
            self.assertNotIn("present", c)
            self.assertEqual(c["outfit"]["addons"], bit)
            self.assertTrue(
                any(
                    s["track"].endswith("/side_decision")
                    and s["minimum"] == side
                    and s["maximum"] == side
                    and s["preserve"]
                    for s in c["storage"]
                )
            )
        for name, item in [("crest", 10199), ("tribal", 10198)]:
            c = callbacks["l1-warmaster-" + name]
            self.assertEqual(
                c["take"], [{"item": f"oteryn:item.tibia.i{item}", "count": 1}]
            )
            self.assertTrue(
                any(
                    s["track"].endswith("/questline")
                    and s["minimum"] == 27
                    and s["preserve"]
                    for s in c["storage"]
                )
            )
        for name, item in [("cape", 11701), ("hat", 11700)]:
            self.assertEqual(
                callbacks["l1-wayfarer-" + name]["take"],
                [{"item": f"oteryn:item.tibia.i{item}", "count": 1}],
            )

    def test_palimuth_base_completion_does_not_require_his_side(self):
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        palimuth = callbacks["l1-yalaharian-base-palimuth"]
        self.assertFalse(
            any(s["track"].endswith("/side_decision") for s in palimuth["storage"])
        )
        yalahari = callbacks["l1-yalaharian-base-yalahari"]
        self.assertTrue(
            any(
                s["track"].endswith("/side_decision")
                and s["minimum"] == 2
                and s["maximum"] == 2
                and s["preserve"]
                for s in yalahari["storage"]
            )
        )
        for callback in (palimuth, yalahari):
            for suffix, maximum in (("/door_to_reward", 1), ("/mission10", 4)):
                state = next(
                    s for s in callback["storage"] if s["track"].endswith(suffix)
                )
                self.assertEqual(
                    (state["minimum"], state["maximum"], state["set"]),
                    (-1, maximum, maximum),
                )

    def test_wardrobe_rewards_use_exact_native_source_objects_and_once_guards(self):
        import quest_batch4

        worlds = json.loads(
            self.outputs["content/quests/shared-outfit-callbacks.json"]
        )["callbacks"]
        self.assertEqual(len(worlds), 2)
        for world, expected in zip(
            worlds,
            [
                (33053, 31020, -7, 5862, "warmaster"),
                (33073, 31173, -8, 11431, "wayfarer"),
            ],
        ):
            x, y, z, item, outfit = expected
            self.assertEqual(
                world["selector"],
                {
                    "position": {"x": x, "y": y, "floor": z},
                    "unique": None,
                    "action": None,
                    "appearance": item,
                },
            )
            self.assertEqual(
                world["effects"]["outfit_reward"],
                {"outfit": "oteryn:outfit." + outfit, "addons": 0},
            )
            import sys

            sys.path.insert(0, str(q.ROOT / "tools/content-schema/world-authoring"))
            import world_region_codec as codec

            index = json.loads(
                (q.ROOT / "content/world/placements/index.json").read_bytes()
            )
            region = (
                q.ROOT
                / f"content/world/placements/region-z{-z:02}-x{x // 256:03}-y{y // 256:03}.b3"
            )
            matches = [
                attrs
                for _, tiles in codec.decode_region(region.read_bytes())[3]
                for tx, ty, _, _, _, items in tiles
                if (tx, ty) == (x, y)
                for palette, depth, attrs in items
                if depth == 0 and index["palette"][palette]["source_item_id"] == item
            ]
            self.assertEqual(len(matches), 1, "exact native wardrobe target")
            quest_batch4.provenance(world["sources"], world["key"], outfit=True)
            quest_batch4.validate_effects(world, world["key"])
            with self.assertRaises(ValueError):
                quest_batch4.provenance(world["sources"], world["key"])
            bad = copy.deepcopy(world)
            for state in bad["storage"]:
                state["set"] = state["minimum"]
            with self.assertRaises(ValueError):
                quest_batch4.validate_effects(bad, bad["key"])

    def test_accepted_legacy_base_entitlements_keep_their_exact_mapping_and_provenance(
        self,
    ):
        mappings = {
            r["grant_key"]: r for r in self.author["document"]["grant_mappings"]
        }
        for path, outfit, provenance in [
            (
                "soul-war/revenant-base",
                "revenant",
                "crystal-201189f-soul-war-revenant-v1",
            ),
            (
                "rotten-blood/decaying-defender-base",
                "decaying_defender",
                "owner-pr2784-decaying-defender-base-v1",
            ),
        ]:
            row = mappings["oteryn:appearance-grant/quest/" + path]
            self.assertEqual(
                row["target"],
                {"kind": "Outfit", "outfit_key": "oteryn:outfit." + outfit},
            )
            self.assertEqual(row["compatible_provenance"], [provenance])
        promotion = next(
            p for p in self.author["promotions"] if p["path"] == "/grant_mappings"
        )
        self.assertEqual(promotion["source_kind"], "OWNER_DECISION")

    def test_every_exchange_item_has_native_custody_facts(self):
        rows = json.loads(
            (
                q.ROOT / "content/items/definitions/spell-native-profiles.json"
            ).read_bytes()
        )["records"]
        native = {r["production_definition"]["production_key"]: r for r in rows}
        for callback in self.callbacks["callbacks"]:
            items = (
                callback["take"]
                + callback.get("present", [])
                + ([callback["give"]] if callback["give"] else [])
            )
            for item in items:
                self.assertTrue(item["item"] in native, item["item"])
                row = native[item["item"]]
                self.assertTrue(row["admission"]["materializable"])
                self.assertIn(
                    "CharacterInventory", row["admission"]["legal_destinations"]
                )


if __name__ == "__main__":
    unittest.main()

"""Carry already admitted quest offering and chest definitions into the native Item provider."""

import copy
import difflib
import hashlib
import json
import sys
import xml.etree.ElementTree as ET

import timed_item_profiles as timed
import writable_item_profiles as writing
from native_profile_composition import encode_native_profile

SOURCE = "imports/canary/items-xml/items.xml"
SOURCE_SHA256 = "1cf2992cdd7cc5b97bcf930b8c89676ec1627170008e995fd2576110e26022f2"
# Crystal201189f:data-global/startup/tables/chest.lua:799-817. These exact
# ordinary one-Item claims already have canonical materialization, equipment and
# physical facts. They need no new Item owner or charged-instance policy.
DEMON_HELMET_REWARDS = {
    "oteryn:reward-claim.quest.u6_4.demon_helmet.rewards.steel_boots": "oteryn:item.tibia.i3554",
    "oteryn:reward-claim.quest.u6_4.demon_helmet.rewards.demon_helmet": "oteryn:item.tibia.i3387",
    "oteryn:reward-claim.quest.u6_4.demon_helmet.rewards.demon_shield": "oteryn:item.tibia.i3420",
}
# These T..Z source chests carry already-admitted Item facts into the native
# provider. No quest progress or access puzzle is inferred here.
QUESTPC4_REWARD_QUESTS = {
    "canary:quest/the_ape_city_quest",
    "canary:quest/the_explorer_society_quest",
    "canary:quest/the_hidden_city_of_beregar_quest",
    "canary:quest/the_inquisition_quest",
    "canary:quest/the_pits_of_inferno_quest",
    "canary:quest/the_thieves_guild_quest",
    "canary:quest/the_white_raven_monastery_quest",
    "canary:quest/threatened_dreams_quest",
    "canary:quest/throwing_star_quest",
    "canary:quest/time_ring_quest",
    "canary:quest/to_blind_the_enemy_quest",
    "canary:quest/to_outfox_a_fox_quest",
    "canary:quest/tomes_of_knowledge_quest",
    "canary:quest/triangle_tower_quest",
    "canary:quest/troll_cave_quest",
    "canary:quest/vampire_hunter_quest",
    "canary:quest/vampire_shield_quest",
    "canary:quest/waterfall_quest",
    "canary:quest/wedding_ring_quest",
    "canary:quest/what_a_foolish_quest",
}

CHEST_PROFILES = "tools/content-schema/native-gameplay/quest-chest-item-profiles.json"
CHEST_IDS = {1777, 2436, 2438, 2473, 2474}
EXPLORER_QUEST = "oteryn:quest.the_explorer_society_quest"
OUTLAW_TREASURE = "oteryn:quest-callback/outlaw-camp-treasure"
# Crystal 201189f data/items/items.xml: filled kits and samples weigh more
# than the empty vessels. The canonical catalogue inherited the empty weights.
EXPLORER_SAMPLE_WEIGHTS = {
    f"oteryn:item.tibia.i{number}": weights
    for number, weights in (
        (4864, (700, 800)),
        (4865, (700, 800)),
        (4866, (700, 800)),
        (4868, (1800, 2000)),
        (4869, (1800, 2000)),
        (4870, (1800, 2000)),
    )
}
MOLTEN_GOLD = "oteryn:item.tibia.i12804"
# Crystal 201189f data-global/scripts/quests/the_dream_courts/actions_strange_bucket.lua:20-24,32-47.
# Cyclopedia items.jsonl:3697-3699 and Crystal data/items/items.xml:55486-55500
# agree on the three fill levels' weights and terminal expiry times.
ECTOPLASM_BUCKETS = frozenset(f"oteryn:item.tibia.i{n}" for n in (29307, 29308, 29309))
ICE_SAMPLE = "oteryn:item.tibia.i4837"
EXPLORER_TRACING_SHEETS = {"oteryn:item.tibia.i4842", "oteryn:item.tibia.i4843"}
# Orc powder already uses the world-change Item owner, later in native composition.
EXPLORER_WORLD_CHANGE_ITEMS = {"oteryn:item.tibia.i13974"}


def callback_items(callback):
    effects = callback.get("effects") or {}
    give = (
        callback.get("give")
        or callback.get("item_reward")
        or effects.get("item_reward")
    )
    rewards = [give] + [
        entry.get("reward")
        for entry in (effects.get("reward_draw") or {}).get("outcomes", [])
    ]
    for reward in filter(None, rewards):
        yield reward["item"]
        for field in ("contents", "backpack_outputs", "additional"):
            yield from (child["item"] for child in reward.get(field, []))
    pool = effects.get("mount_filtered_rewards")
    if pool:
        yield from (entry["item"] for entry in pool["alternatives"])
    for field in ("take", "present", "offerings"):
        yield from (item["item"] for item in callback.get(field, []))
    yield from (item["item"] for item in effects.get("carried_inputs", []))
    tool = callback.get("item_on_target")
    if tool:
        yield tool["item"]
        if tool.get("replacement"):
            yield tool["replacement"]


def admit_map_carriers(root, document):
    """Retain the exact source physics for restored map chest entries."""
    overlay = json.loads((root / CHEST_PROFILES).read_bytes())
    rows = overlay["records"]
    keys = [r["production_definition"]["production_key"] for r in rows]
    if (
        overlay["schema"] != "OTERYN_NATIVE_QUEST_CHEST_ITEM_PROFILES/v1"
        or overlay["source_revision"] != "99902524e052f37574194466c2949c576e4ab269"
        or len(keys) != len(CHEST_IDS)
        or set(keys) != {f"oteryn:item.tibia.i{i}" for i in CHEST_IDS}
    ):
        raise ValueError("QUEST_CHEST_ITEM_PROFILE_SET")
    existing = {
        row["production_definition"]["production_key"]: row
        for row in document["records"]
    }
    for row in rows:
        key = row["production_definition"]["production_key"]
        if key in existing:
            if existing[key] != row:
                raise ValueError("QUEST_CHEST_ITEM_PROFILE_CONFLICT")
        else:
            document["records"].append(row)


def admit_route_scenery(root, generated, profile_path, manifest_path, order, canonical):
    import authored_static_item_constructors
    import key_door_item_profiles
    import qengine_reward_item_profiles as donor

    # The Folda corridor carries stones, bloodstains, a bone and patches of ice.
    folda = (
        1854,
        1855,
        1856,
        1857,
        1858,
        1865,
        1866,
        1867,
        2697,
        2698,
        3115,
        6487,
        6715,
        6716,
    )
    # The New Frontier ramp, Outlaw Camp debris and Ape City jar and statue states.
    movement = {
        **dict.fromkeys(folda, False),
        1953: False,
        6484: False,
        4850: True,
        4851: True,
        4995: True,
        4996: True,
        7872: False,  # Crystal Cathedral wall note (actions_note.lua:19).
    }
    # Crystal 201189f8 data/items/items.xml:4618-4624,7640-7647 agrees with the retained XML.
    # The appearance flags make intact bars solid and trashed bars walkable.
    movement.update(dict.fromkeys(range(2291, 2297), True))
    movement.update({3145: False, 3146: False})
    # The captured Outlaw and Alawar placements use three locked doors. The
    # second Alawar door also needs its unlocked and open counterparts.
    doors = {6251: True, 7033: True, 7034: True, 7035: False, 7042: True}
    movement.update(doors)
    # Crystal action_fairies_release.lua:46–48 transforms the solid captive
    # fairy into a solid free fairy until the thirty-second reset.
    movement[25797] = True
    key_doors = {
        row["production_definition"]["production_key"]: row
        for row in json.loads((root / key_door_item_profiles.PATH).read_bytes())[
            "records"
        ]
    }
    document = json.loads(generated[profile_path])
    existing = {
        row["production_definition"]["production_key"]: row
        for row in document["records"]
    }
    missing = set()
    for identifier, solid in movement.items():
        key = f"oteryn:item.tibia.i{identifier}"
        prior = existing.get(key)
        if prior is None:
            missing.add(identifier)
            continue
        portable = identifier == 3115
        # M01c already owns the exact ground-only form of the shared Alawar doors.
        ground_only_door = identifier in doors and prior == key_doors.get(key)
        admission = prior["admission"]
        attributes = prior["attributes"]
        physical = prior["semantics"]["physical"].get("value", {})
        motion = attributes.get("blocks_movement")
        if (
            prior["production_binding"]["disposition"] != "EXACT"
            or admission["materializable"] != (portable or ground_only_door)
            or (ground_only_door and admission["legal_destinations"] != ["Ground"])
            or physical.get("movable") != writing.known(portable)
            or physical.get("pickupable") != writing.known(portable)
            or (motion is not solid and not (portable and motion is None))
            or (
                identifier in doors and attributes.get("blocks_projectile") is not solid
            )
        ):
            raise ValueError(f"QUEST_ROUTE_SCENERY_PROFILE_CONFLICT:{key}")
        if portable and motion is None:
            attributes["blocks_movement"] = False
    if not missing:
        write_provider(
            generated, profile_path, manifest_path, order, canonical, document
        )
        return
    source = donor.source
    xml = (root / donor.XML).read_bytes()
    appearances = (root / donor.CLIENT).read_bytes()
    if (
        hashlib.sha256(xml).hexdigest() != donor.XML_SHA
        or hashlib.sha256(appearances).hexdigest() != donor.CLIENT_SHA
    ):
        raise ValueError("QUEST_ROUTE_SCENERY_SOURCE_PIN")
    nodes = source.xml_index(xml)
    objects = source.engine_items.load_appearance_objects(appearances)
    bindings = source.binding_index(
        (root / "imports/crystalserver/bindings/items.json").read_bytes()
    )
    definitions = authored_static_item_constructors.definitions(root)
    facts = source.policies(appearances, xml, missing)
    if {row["server_item_id"] for row in facts} != missing:
        raise ValueError("QUEST_ROUTE_SCENERY_SOURCE_SET")
    records = []
    for row in facts:
        identifier = row["server_item_id"]
        key = f"oteryn:item.tibia.i{identifier}"
        portable = identifier == 3115
        if (
            row["movable"] != portable
            or row["pickupable"] != portable
            or row["ground"]
            or row["block_solid"] != movement[identifier]
            or (
                identifier in doors
                and (
                    row["dynamic_kind"] != "door"
                    or row["block_projectile"] != doors[identifier]
                )
            )
            or definitions[key]["materializable"] != portable
        ):
            raise ValueError(f"QUEST_ROUTE_SCENERY_SOURCE_PHYSICS:{identifier}")
        record = source.profile(
            identifier, nodes[identifier], objects[identifier], row, bindings, None
        )
        record["admission"]["materializable"] = portable
        records.append(record)
    bound = source.bind_profiles(
        {"schema": "OTERYN_NATIVE_ITEM_PROFILES/v1", "records": records},
        bindings,
        missing,
    )
    document["records"].extend(bound["records"])
    write_provider(generated, profile_path, manifest_path, order, canonical, document)


def complete_native_stack(root, record, definition, binding):
    """Fill only unqualified stack facts; established native facts keep authority."""
    identity = definition["identity"]
    expected = {
        "family": identity["family"],
        "production_key": identity["key"],
        "revision_ref": identity["revision"],
    }
    if (
        record["production_definition"] != expected
        or record["production_binding"] != binding
    ):
        raise ValueError("QUEST_CALLBACK_NATIVE_IDENTITY")
    admission = record["admission"]
    if (
        not admission["materializable"]
        or "CharacterInventory" not in admission["legal_destinations"]
        or admission["stack_class"] != definition["stack_class"]
    ):
        raise ValueError("QUEST_CALLBACK_NATIVE_ITEM_NOT_ADMITTED")
    semantics = record["semantics"]
    physical = semantics["physical"]
    weight = physical.get("value", {}).get("weight", {})
    if (
        physical.get("state") != "KNOWN"
        or weight.get("state") != "KNOWN"
        or type(weight.get("value")) is not int
        or not 0 <= weight["value"] <= 0xFFFFFFFF
        or any(
            physical["value"].get(field) != {"state": "KNOWN", "value": True}
            for field in ("movable", "pickupable")
        )
    ):
        raise ValueError("QUEST_CALLBACK_NATIVE_PHYSICAL_INCOMPLETE")
    if admission["stack_class"] == "StackCapable":
        observed, accepted = semantics["stack"], definition["semantics"]["stack"]
        if observed.get("state") == "UNKNOWN" and accepted.get("state") == "KNOWN":
            semantics["stack"] = copy.deepcopy(accepted)
        elif observed.get("state") == accepted.get("state") == "KNOWN":
            for field in ("stackable", "stack_max"):
                if (
                    observed["value"][field].get("state") == "UNKNOWN"
                    and accepted["value"][field].get("state") == "KNOWN"
                ):
                    observed["value"][field] = copy.deepcopy(accepted["value"][field])
        stack = semantics["stack"]
        maximum = stack.get("value", {}).get("stack_max", {})
        if (
            stack.get("state") != "KNOWN"
            or stack["value"].get("stackable") != {"state": "KNOWN", "value": True}
            or maximum.get("state") != "KNOWN"
            or type(maximum.get("value")) is not int
            or not 1 <= maximum["value"] <= 100
        ):
            raise ValueError("QUEST_CALLBACK_NATIVE_STACK_INCOMPLETE")
    expected_container = definition["semantics"]["container"]
    if expected_container.get("state") == "KNOWN":
        expected_capacity = expected_container["value"]["capacity"]
        if expected_capacity.get("state") == "KNOWN":
            container = semantics["container"]
            if (
                container.get("state") != "KNOWN"
                or container["value"]["capacity"] != expected_capacity
            ):
                raise ValueError("QUEST_CALLBACK_NATIVE_CONTAINER_INCOMPLETE")
    # The merged chest cohort owns these accepted rounded weights; retain the
    # raw Trader capture, and reconcile only its exact reviewed leaf pairs.
    from hireling_item_profiles import MERGED_MAIN_NATIVE_WEIGHTS

    decision = MERGED_MAIN_NATIVE_WEIGHTS.get(identity["key"])
    if decision is not None:
        accepted, donor, _ = decision
        canonical_weight = definition["semantics"]["physical"]["value"]["weight"]
        observed_weight = semantics["physical"]["value"]["weight"]
        if canonical_weight != {
            "state": "KNOWN",
            "value": accepted,
        } or observed_weight not in (
            {"state": "KNOWN", "value": accepted},
            {"state": "KNOWN", "value": donor},
        ):
            raise ValueError("QUEST_CALLBACK_SHARED_WEIGHT_DRIFT")
        semantics["physical"]["value"]["weight"] = copy.deepcopy(canonical_weight)
    # Other native cohorts may already carry this exact chest child. Retain
    # their known facts, but do not lose the canonical food/potion, protection
    # or trade policy merely because the physical Item was admitted first.
    for group, fact in grant_semantics(root, definition).items():
        # I05/TIMED owns these ability groups, including deliberately UNKNOWN
        # inactive forms. Filling them from canonical chest facts would add the
        # inactive bonus to the active form's bonus when the ring is worn.
        if group == "skill_modifiers" and identity["key"] in {
            f"oteryn:item.tibia.i{number}" for number in timed.IDS
        }:
            continue
        if fact.get("state") == "KNOWN" and semantics.get(
            group, {"state": "UNKNOWN"}
        ).get("state") in ("UNKNOWN", "NOT_APPLICABLE"):
            semantics[group] = copy.deepcopy(fact)


def grant_semantics(root, definition):
    """Carry source text facts without inventing an unqualified player-write policy."""
    semantics = copy.deepcopy(definition["semantics"])
    # MP01: the native owner completes the equip level and vocations of 91 weapons.
    import weapon_equip_requirements

    semantics = weapon_equip_requirements.complete_semantics(
        root, definition["identity"]["key"], semantics
    )
    # Canary04b83b5:data/items/items.xml:16088-16091. The admitted poem
    # scroll has an unknown canonical weight, but this exact donor explicitly
    # supplies 120 centi-oz. Preserve the canonical record and known native facts.
    if (
        definition["identity"]["key"] == "oteryn:item.tibia.i5952"
        and semantics["physical"].get("state") == "KNOWN"
        and semantics["physical"]["value"].get("weight") == {"state": "UNKNOWN"}
    ):
        raw = (root / SOURCE).read_bytes()
        if hashlib.sha256(raw).hexdigest() != SOURCE_SHA256:
            raise ValueError("QUEST_CALLBACK_SOURCE_DIGEST")
        witnesses = ET.fromstring(raw).findall(
            "item[@id='5952']/attribute[@key='weight']"
        )
        if len(witnesses) != 1 or witnesses[0].get("value") != "120":
            raise ValueError("QUEST_CALLBACK_POEM_SCROLL_WEIGHT_DRIFT")
        semantics["physical"]["value"]["weight"] = {"state": "KNOWN", "value": 120}
    text = semantics["readable_writeable"]
    if text.get("state") != "KNOWN" or text["value"]["writeable"] != writing.known(
        True
    ):
        return semantics
    maximum = text["value"]["max_text_length"]
    if (
        maximum.get("state") == "KNOWN"
        and type(maximum.get("value")) is int
        and 1 <= maximum["value"] <= writing.MAX_CHARACTERS
    ):
        return semantics
    # A source-writable sheet with no qualified limit is still a valid authored
    # quest-text carrier (PR2770 Q13). The existing WRITE owner classifies it as
    # READ_ONLY_OR_ZERO_LIMIT. Reuse that pinned qualification: retain the
    # canonical source facts and grant admission, but assert no player WRITE
    # authority and invent neither a text limit nor a write-once target.
    expected = writing.outputs(root)[writing.PATH]
    if (root / writing.PATH).read_bytes() != expected:
        raise ValueError("QUEST_CALLBACK_WRITABLE_PROFILE_DRIFT")
    profile = next(
        (
            row
            for row in json.loads(expected)["records"]
            if row["item"] == definition["identity"]
        ),
        None,
    )
    if (
        profile is None
        or profile["qualification"] != "READ_ONLY_OR_ZERO_LIMIT"
        or profile["max_characters"] != 0
        or profile["writable"] is not True
        or profile["readable"] is not True
        or profile["write_once_to"] is not None
        or maximum != {"state": "UNKNOWN"}
        or text["value"]["readable"] != writing.known(True)
        or text["value"]["write_once_target"] != {"state": "UNKNOWN"}
    ):
        raise ValueError("QUEST_CALLBACK_WRITABLE_GRANT_UNQUALIFIED")
    writing.owner_replace(
        text["value"], "writeable", {"state": "UNKNOWN"}, [writing.known(True)]
    )
    return semantics


def requested_keys(root, extra_keys=()):
    keys, _, _ = _requested_inputs(root, extra_keys)
    return keys


Q115_ROSHAMUUL_ITEMS = frozenset(
    f"oteryn:item.tibia.i{number}" for number in (20029, 20047, 20094, 20189, 20190)
)


def _requested_inputs(root, extra_keys=(), railway=True, *, native_profile_admission=False):
    # Retain both the selected startup source cohort and authored callback custody.
    sys.path.insert(0, str(root / "tools/content-schema/world-authoring"))
    from quest_chest_bindings import (
        numbered_key_claim,
        source_key_claim,
        supported_claim,
    )

    sys.path.insert(
        0, str((root / "tools/content-schema/reward-claim-authoring").resolve())
    )

    sys.path.insert(0, str(root / "tools/content-schema/reward-claim-authoring"))

    callbacks = json.loads((root / "content/quests/world-callbacks.json").read_bytes())
    keys = {
        offering["item"]
        for callback in callbacks["callbacks"]
        for offering in callback["offerings"]
    }
    # The Ape City binding issues these portable quest Items from Crystal's
    # Hairycles exchange and Holy Ape Hair footprint. Use the existing
    # exact-identity custody qualification, without granting other item behavior.
    authored_keys = {"oteryn:item.tibia.i4832", "oteryn:item.tibia.i4835"}
    # The pinned Shattered Isles and New Frontier bindings use these portable
    # Items for the ring, poem, pillow and bait exchanges and the rake action.
    authored_keys.update(
        f"oteryn:item.tibia.i{number}" for number in (3452, 6093, 6105, 6119, 9843)
    )
    # Crystal actions_old_desk.lua grants the old silver key used by the lantern.
    authored_keys.add("oteryn:item.tibia.i23733")
    # Quest parchment: the Explorer Society Bonelord Secret mission takes its own Item
    # (4846), so no callback requests this source-qualified profile any more.
    authored_keys.add("oteryn:item.tibia.i173")
    # Crystal 201189f: quest_system2.lua and Lazaran both grant the same skull.
    authored_keys.add("oteryn:item.tibia.i10159")
    authored_keys.add(MOLTEN_GOLD)
    authored_keys.update(ECTOPLASM_BUCKETS)
    # Put-out torches (Crystal 201189f data/items/items.xml:6323-6339). Lighting a
    # torch is refused until every one of its stages 2920-2926 has a native profile.
    authored_keys.update(("oteryn:item.tibia.i2922", "oteryn:item.tibia.i2924"))
    # The Chyllfroest recipe joins the tinder box and the fireproof horn into this
    # portable melting horn (Crystal 201189f data/items/items.xml:41285-41289).
    authored_keys.add("oteryn:item.tibia.i20355")
    # Troubled Animals grants the notes, whelp fur, feathers, and Fae Talisman.
    authored_keys.update(f"oteryn:item.tibia.i{number}" for number in (25238, 25242, 25244, 25295))
    # Crystal 201189f quest rewards handed out by callbacks outside the lists below:
    # Dreamer's Challenge tokens (actions_tic_tac.lua), the Shattered Isles letter to
    # Eremo, the Rookie Guard war wolf skin and the two Lightbearer Fafnar trophies.
    authored_keys.update(
        f"oteryn:item.tibia.i{number}" for number in (3547, 3548, 6113, 9626, 9627, 12740)
    )
    keys.update(authored_keys)
    authored_callbacks = []
    explorer_npc = root / "content/quests/npc-callbacks/explorer-society.json"
    quest_content = [
        callback
        for callback in callbacks["callbacks"]
        if callback["quest"] == EXPLORER_QUEST
        or callback["key"] == OUTLAW_TREASURE
        or isinstance(callback.get("effects"), dict)
        and callback["effects"].get("mount_filtered_rewards")
    ]
    if explorer_npc.is_file():
        quest_content.extend(json.loads(explorer_npc.read_bytes())["callbacks"])
    quest_content_items = {
        key for callback in quest_content for key in callback_items(callback)
    }
    quest_content_items.difference_update(EXPLORER_WORLD_CHANGE_ITEMS)
    keys.update(quest_content_items)
    authored_keys.update(quest_content_items - {ICE_SAMPLE})
    if railway:
        beregar = json.loads((root / "content/quests/world-callbacks/beregar-railway.json").read_bytes())
        beregar_inputs = {key for callback in beregar["callbacks"] for key in callback_items(callback)}
        # The Writing provider already qualifies the document of the tunnelling guide.
        beregar_inputs.discard("oteryn:item.tibia.i2832")
        keys.update(beregar_inputs)
        authored_keys.update(beregar_inputs)
    # Executable authored callbacks use the same exact canonical/native Item
    # qualification as source chests. Include every output, never a partial bag.
    itemcap_packet = (
        root / "tools/content-schema/native-gameplay/itemcap-portable-source.json"
    )
    itemcap_cohort = (
        {
            f"oteryn:item.tibia.i{row['id']}"
            for row in json.loads(itemcap_packet.read_bytes())["candidates"]
        }
        if itemcap_packet.is_file()
        else set()
    )
    # A ware the Global client trades in Market is qualified by that packet's owner.
    market_wares = {
        row["production_definition"]["production_key"]
        for row in json.loads(
            (
                root
                / "tools/content-schema/native-gameplay/market-ware-item-profiles.json"
            ).read_bytes()
        )["records"]
    }
    for relative in (
        "authored-world-callbacks.json",
        "chosen-reward-callbacks.json",
        "npc-callbacks/quest-contacts.json",
        "npc-callbacks/too-hot-finale.json",
        "npc-callbacks/unnatural-selection-journey.json",
        "world-callbacks/quest-contacts.json",
        "world-callbacks/children-grease.json",
        "world-callbacks/crystal-wand.json",
        "world-callbacks/m07-realm-trial.json",
        "world-callbacks/qm48-mammoth.json",
        "world-callbacks/unnatural-selection-journey.json",
    ):
        path = root / "content/quests" / relative
        if not path.is_file():
            continue
        for callback in json.loads(path.read_bytes())["callbacks"]:
            authored_callbacks.append(callback)
            items = set(callback_items(callback))
            # Typed intake uses the existing native fluid Item owner.
            items.difference_update(
                part["item"] for part in callback.get("take", []) if "fluid_subtype" in part
            )
            # Their Master's Voice shares the existing World Change provider.
            if (
                callback.get("key")
                == "oteryn:quest-reward/their-masters-voice-slime-gobbler"
            ):
                items.discard(callback["give"]["item"])
            # The Writing provider already qualifies the Tactical Map.
            items.discard("oteryn:item.tibia.i637")
            # The q115 Roshamuul tea and dream callbacks use Items that the
            # global lowering and the QENGINE reward provider already qualify;
            # sealing their headers here would drop that portable admission.
            if callback.get("key", "").startswith("oteryn:quest-callback/authored-q115-"):
                items.difference_update(Q115_ROSHAMUUL_ITEMS)
            # The closed ITEMCAP cohort owns these Items' headers and typed
            # custody facts; a callback that names one uses that owner.
            items.difference_update(itemcap_cohort)
            items.difference_update(market_wares)
            authored_keys.update(items)
            keys.update(items)
    # Feyrist uses the exact qualified custody owner for Fairy Treasure and
    # the barrier's new rewards. The six ordinary vessel forms already have
    # native source profiles, including their verified movement attributes.
    journey = root / "content/quests/authored-bindings/threatened_dreams_journey.json"
    if journey.is_file():
        for quest in json.loads(journey.read_bytes())["quests"]:
            for stage in quest["stages"]:
                trigger = stage["trigger"]
                key = stage["key"]
                if trigger["kind"] == "carried_use" or key.startswith("deliver-present-"):
                    callback = trigger["callback"]
                    authored_callbacks.append(callback)
                    items = set(callback_items(callback))
                elif key in {"light-moon-permanent", "light-star-permanent", "light-sun-permanent"}:
                    items = {trigger["callback"]["item_on_target"]["replacement"]}
                elif key == "maelyrra-barrier-restored":
                    items = {trigger["callback"]["give"]["item"]}
                elif key.startswith("swan-pond-"):
                    items = {trigger["callback"]["effects"]["item_reward"]["item"]}
                else:
                    continue
                authored_keys.update(items)
                keys.update(items)
    classic_pickups = root / "content/quests/world-callbacks/cursed-crystal.json"
    if classic_pickups.is_file():
        keys.update(
            reward["item"]
            for callback in json.loads(classic_pickups.read_bytes())["callbacks"]
            if (reward := callback.get("effects", {}).get("item_reward"))
        )
    # Retain the Outlaw Camp terminal bag and its native Item profiles.
    outlaw = json.loads(
        (
            root / "content/quests/authored-bindings/outlaw_camp_journey.json"
        ).read_bytes()
    )
    (reward,) = [
        stage["trigger"]["callback"]["effects"]["item_reward"]
        for quest in outlaw["quests"]
        for stage in quest["stages"]
        if stage["completes"]
    ]
    keys.add(reward["item"])
    keys.update(item["item"] for item in reward["contents"])
    # Rotten Blood's fixed Rust callback is not part of the JSON inventory.
    # Crystal 201189f actions_sacrifice.lua:4-29 requires this canonical Item;
    # apply the same pinned source, exact binding and portability checks below.
    keys.add("oteryn:item.tibia.i32594")
    # Crystal 201189f data-global/monster/quests/the_elemental_spheres/
    # ice_overlord.lua:45,69-73: this reward boss always drops flawless ice
    # crystal. Its already-admitted canonical facts must reach the native
    # inventory provider so personal reward settlement can finish the death.
    keys.add("oteryn:item.tibia.i942")
    # M07's Rust-authored Lion trials need the same native physical Item owner.
    import lion_trial_item_profiles

    keys.update(
        f"oteryn:item.tibia.i{i}" for i in lion_trial_item_profiles.SOURCE_RECORDS
    )
    # Crystal 201189f movements_lions_rock.lua:54-108: the native STEP
    # amphora grants this canonical scroll; it is authored in Rust, not JSON.
    keys.add("oteryn:item.tibia.i21467")
    # Crystal201189f chest.lua:508-513: Fanfare's key3520 uses the already
    # admitted bone key2973. Its key-binding hold is separate from Item admission.
    keys.add('oteryn:item.tibia.i2973')
    # Admit both Ghostsilver Lantern forms before the QC ground qualification.
    # Existing characters can still own the unlit form from the old claim.
    keys.update(("oteryn:item.tibia.i23734", "oteryn:item.tibia.i23738"))
    # Restored startup chest selectors must carry their exact ready reward into
    # the native provider too. Otherwise a correctly bound chest has nothing to
    # mint (notably Nightmare Teddy). This is the selected cohort, not a general
    # promotion of held source definitions.
    selected_chests = {
        row["claim"]
        for path in sorted(
            (
                root
                / "tools/content-schema/world-authoring/samples/quest-chest-bindings"
            ).glob("*.json")
        )
        for row in json.loads(path.read_bytes())["bindings"]
    }
    keys.update(extra_keys)
    for callback in callbacks["callbacks"]:
        if callback.get("effects", {}).get("reward_draw"):
            draw_items = set(callback_items(callback))
            keys.update(draw_items)
            authored_keys.update(draw_items)
        item = callback.get("item_on_target")
        if item:
            keys.add(item["item"])
            if item.get("replacement"):
                keys.add(item["replacement"])
    # These source chests also advance a quest track. Their Item definitions
    # already have canonical admission; retain the same proof in the native provider.
    for path in sorted(
        (root / "content/interactions/reward_claims").glob("reward-claim*.json")
    ):
        for row in json.loads(path.read_bytes())["records"]:
            definition = row["definition"]
            if definition["identity"]["key"] in selected_chests:
                if not supported_claim(definition):
                    raise ValueError("SELECTED_QUEST_CHEST_REWARD_NOT_READY")
                # Charge, container and text recipes enter through their existing
                # native projections below, keeping the complete reward closure.
                if (
                    definition.get("readiness") == "ready"
                    or numbered_key_claim(definition) is not None
                    or source_key_claim(definition)
                ):
                    keys.update(
                        item["item"]["key"]
                        for placement in definition["placements"]
                        for item in placement["reward"]["items"]
                    )
                selected_chests.remove(definition["identity"]["key"])
            # QUEST-FINISH owner scope: retain the donor record as evidence,
            # but do not admit Dawnport's rewards into the Newhaven start path.
            if definition.get("quest", {}).get("key") == "canary:quest/dawnport_quest":
                continue
            demon_item = DEMON_HELMET_REWARDS.get(definition["identity"]["key"])
            if demon_item is not None:
                placements = definition["placements"]
                expected = [
                    {
                        "count": 1,
                        "item": {
                            "family": "Item",
                            "key": demon_item,
                            "revision": "definition-r1",
                        },
                    }
                ]
                if (
                    definition.get("readiness") != "ready"
                    or len(placements) != 1
                    or placements[0]["reward"]["items"] != expected
                ):
                    raise ValueError("DEMON_HELMET_QUALIFIED_CLAIM_CHANGED")
                keys.add(demon_item)
            # Crystal201189f chest.lua:556: UID5024 grants the already-canonical
            # silver key3700. KEY owns its native numbered instance; the claim's
            # historical waiting_implementation flag is not an Item hold.
            # Crystal 201189f chest.lua: UID5018 is the Fanfare access key.
            # It grants a numbered key but never a canonical quest transition.
            if definition["identity"]["key"] == "oteryn:reward-claim.quest.key.id3520":
                placements = definition["placements"]
                key = "oteryn:item.tibia.i2973"
                expected = {
                    "items": [
                        {
                            "count": 1,
                            "item": {
                                "family": "Item",
                                "key": key,
                                "revision": "definition-r1",
                            },
                        }
                    ],
                    "key_binding": "canary:door-key/3520",
                }
                if (
                    len(placements) != 1
                    or placements[0]["reward"] != expected
                    or placements[0].get("quest_transition") is not None
                    or placements[0]["source_binding"]["project_position"]
                    != {"x": 32376, "y": 31802, "z": 7}
                    or {"server": "crystalserver", "unique_id": 5018}
                    not in placements[0]["source_binding"]["legacy_unique_ids"]
                ):
                    raise ValueError("FANFARE_ACCESS_KEY_CLAIM_CHANGED")
                keys.add(key)
            if definition["identity"]["key"] == "oteryn:reward-claim.quest.key.id3700":
                placements = definition["placements"]
                key = "oteryn:item.tibia.i2971"
                expected = {
                    "items": [
                        {
                            "count": 1,
                            "item": {
                                "family": "Item",
                                "key": key,
                                "revision": "definition-r1",
                            },
                        }
                    ],
                    "key_binding": "canary:door-key/3700",
                }
                if len(placements) != 1 or placements[0]["reward"] != expected:
                    raise ValueError("PITS_OF_INFERNO_KEY_CLAIM_CHANGED")
                keys.add(key)
            # W15b's complete recipe already qualified the canonical root and
            # every child. Carry that whole closure into the native provider;
            # admitting only the visible chest reward would mint a partial bag.
            for placement in definition.get("native_contents", {}).get(
                "placements", []
            ):
                keys.add(placement["root"]["key"])
                keys.update(child["item"]["key"] for child in placement["contents"])
            if definition.get("readiness") == "ready":
                for placement in definition["placements"]:
                    # A ready source reward still needs the same exact native
                    # Item admission when it has no quest-state side effect.
                    keys.update(
                        item["item"]["key"] for item in placement["reward"]["items"]
                    )
    # Falcon repeat owner freezes one of these exact seven source rewards.
    keys.update(
        f"oteryn:item.tibia.i{number}"
        for number in (9081, 28821, 28823, 9058, 6299, 3052, 3035)
    )
    if selected_chests:
        raise ValueError("SELECTED_QUEST_CHEST_MISSING")
    grizzly_path = root / "content/quests/killing-in-the-name-of.json"
    if grizzly_path.is_file():
        grizzly = json.loads(grizzly_path.read_bytes())
        # The fixed Holy Icon entitlement uses its existing canonical identity
        # and admission. Shop Items with unqualified facts are a separate input.
        keys.update(
            f"oteryn:item.tibia.i{task['item']['source_id']}"
            for task in grizzly["tasks"]
            if task.get("item")
        )
    # questpc7_smith_item_profile.py owns the giant smithhammer's complete weapon
    # profile and its Global stack header; the Cyclops chest that also grants it
    # adds no second owner.
    keys.discard("oteryn:item.tibia.i3208")
    authored_keys.discard("oteryn:item.tibia.i3208")
    # world_change_profiles.py owns the Heart of the Sea made by the Deepling vortex.
    keys.discard("oteryn:item.tibia.i14018")
    # It also owns the ham (3583), whose record boss_reward_yield_profiles.py reuses.
    keys.discard("oteryn:item.tibia.i3583")
    authored_keys.discard("oteryn:item.tibia.i3583")
    if not native_profile_admission:
        # Header lowering leaves the ITEMCAP cohort to its own registrar.
        # Native callbacks still need their source-qualified custody profiles.
        authored_keys.difference_update(itemcap_cohort)
    return keys, authored_keys, authored_callbacks


def canonical_source_inputs(root):
    """Authenticate and parse the source once for an ordinary admission pass."""
    raw = (root / SOURCE).read_bytes()
    if hashlib.sha256(raw).hexdigest() != SOURCE_SHA256:
        raise ValueError("QUEST_CALLBACK_SOURCE_DIGEST")
    source_items = ET.fromstring(raw).findall("item")
    return raw, source_items


def complete_ordinary_numbered_keys(root, document):
    # The portable item provider admits the bone key after `admit`.
    _, source_items = canonical_source_inputs(root)
    for record in document["records"]:
        key = record["production_definition"]["production_key"]
        numbered = key.removeprefix("oteryn:item.tibia.i")
        if numbered in NUMBERED_KEYS:
            complete_numbered_key(record, numbered, source_items)


def explorer_sample_definition(definition):
    key = definition["identity"]["key"]
    accepted, donor = EXPLORER_SAMPLE_WEIGHTS[key]
    source = copy.deepcopy(definition)
    weight = source["semantics"]["physical"]["value"]["weight"]
    if weight != {"state": "KNOWN", "value": accepted}:
        raise ValueError("EXPLORER_SAMPLE_WEIGHT_DRIFT:" + key)
    weight["value"] = donor
    return source


# Rewards that mint an instance with an authored key number: Alawar and Outlaw (2970),
# the Secret Library tower (2972) and Krailos (22682). The goblin bone key has only the
# "keys" primary type in Crystal; the older two also carry the engine key type.
NUMBERED_KEYS = {
    "2970": ("type", "key"),
    "2972": ("type", "key"),
    "22682": ("primarytype", "keys"),
}


def complete_numbered_key(record, item_id, source_items):
    attribute, expected = NUMBERED_KEYS[item_id]
    source = [item for item in source_items if item.get("id") == item_id]
    if len(source) != 1 or [
        attr.get("value") for attr in source[0].findall(f"attribute[@key='{attribute}']")
    ] != [expected]:
        raise ValueError("QUEST_CALLBACK_NUMBERED_KEY_SOURCE")
    semantics = record["semantics"]
    classification = semantics.get("classification", {"state": "UNKNOWN"})
    if classification == {"state": "UNKNOWN"}:
        semantics["classification"] = writing.known(
            {
                "item_type": writing.known("KEY"),
                "capabilities": {"state": "UNKNOWN"},
            }
        )
        return
    item_type = classification.get("value", {}).get("item_type")
    if item_type == {"state": "NOT_APPLICABLE"}:
        classification["value"]["item_type"] = writing.known("KEY")
    elif item_type != writing.known("KEY"):
        raise ValueError("QUEST_CALLBACK_NUMBERED_KEY_CLASSIFICATION")


def complete_feyrist_light_equip(document, source_items):
    """The permanent vessels have an ungated Ammo moveevent in Crystal and Canary."""
    slots = {
        "25975": ("absorbpercentdeath", "DEATH"),
        "25976": ("absorbpercentmanadrain", "MANA_DRAIN"),
        "25977": ("absorbpercentfire", "FIRE"),
    }
    for record in document["records"]:
        binding = record["production_binding"]
        if not binding or binding["external_id"] not in slots:
            continue
        source_id = binding["external_id"]
        if record["production_definition"]["production_key"] != f"oteryn:item.tibia.i{source_id}":
            continue
        xml_key, element = slots[source_id]
        source = [row for row in source_items if row.get("id") == source_id]
        if len(source) != 1:
            raise ValueError("FEYRIST_WORN_LIGHT_SOURCE")
        script = source[0].findall("attribute[@key='script']")
        protection = source[0].findall(f"attribute[@key='{xml_key}']")
        equipment = record["semantics"]["equipment"]["value"]["patterns"]["value"]
        if (
            len(script) != 1
            or script[0].get("value") != "moveevent"
            or [(child.get("key"), child.get("value")) for child in script[0]] != [("slot", "ammo")]
            or [row.get("value") for row in protection] != ["5"]
            or len(equipment) != 1
            or equipment[0]["primary_slot"] != writing.known("EXTRA")
            or record["semantics"]["protection"]["value"]["resistances"] != writing.known([
                {"kind": element, "percent": writing.known({"numerator": 5, "denominator": 1})}
            ])
        ):
            raise ValueError("FEYRIST_WORN_LIGHT_EQUIPMENT")
        equipment[0]["level"] = writing.known(0)
        equipment[0]["vocations"] = writing.known([])


def canonical_native_profile(root, definition, matches, source_items):
    """Construct one ordinary profile from the caller's authenticated source inputs."""
    identity = definition["identity"]
    key = identity["key"]
    if (
        not definition["materializable"]
        or definition["stack_class"] not in ("StackCapable", "NonStackable")
        or len(matches) != 1
        or matches[0]["disposition"] != "EXACT"
        or matches[0]["target"] != identity
    ):
        raise ValueError(f"QUEST_CALLBACK_ITEM_NOT_ADMITTED: {key}")
    physical = definition["semantics"]["physical"]
    if physical["state"] != "KNOWN" or any(
        physical["value"][field] != {"state": "KNOWN", "value": True}
        for field in ("movable", "pickupable")
    ):
        raise ValueError("QUEST_CALLBACK_ITEM_NOT_PORTABLE")
    item_id = int(matches[0]["external_id"])
    source_matches = [
        item
        for item in source_items
        if int(item.get("id", item.get("fromid", "0")))
        <= item_id
        <= int(item.get("id", item.get("toid", "0")))
    ]
    if len(source_matches) != 1:
        raise ValueError("QUEST_CALLBACK_SOURCE_ITEM_MISSING")
    speeds = [
        attr
        for attr in source_matches[0].findall("attribute")
        if attr.get("key", "").lower() == "speed"
    ]
    if len(speeds) > 1:
        raise ValueError("QUEST_CALLBACK_DUPLICATE_SPEED")
    # Canary's Abilities constructor defaults speed to zero when XML omits it.
    speed = int(speeds[0].attrib["value"]) if speeds else 0
    record = {
        "authoring": {"item": identity},
        "semantics": grant_semantics(root, definition),
        "attributes": {"speed_bonus": speed},
        "admission": {
            "materializable": True,
            "stack_class": definition["stack_class"],
            "legal_destinations": ["CharacterInventory", "Ground"],
        },
        "production_definition": {
            "family": identity["family"],
            "production_key": key,
            "revision_ref": identity["revision"],
        },
        "production_binding": matches[0],
        "production_binding_qualification": None,
    }
    complete_native_stack(root, record, definition, matches[0])
    return record


def admit(
    root, generated, profile_path, manifest_path, order, canonical, extra_keys=()
):
    keys, authored_keys, authored_callbacks = _requested_inputs(
        root, extra_keys, native_profile_admission=True
    )
    import container_native
    import lion_trial_item_profiles

    document = json.loads(generated[profile_path])
    admit_map_carriers(root, document)
    present = {
        row["production_definition"]["production_key"]: row
        for row in document["records"]
    }
    if len(present) != len(document["records"]):
        raise ValueError("QUEST_CALLBACK_DUPLICATE_NATIVE_ITEM")
    definitions = {}
    for path in sorted((root / "content/items/definitions").glob("items-*.json")):
        for row in json.loads(path.read_bytes())["records"]:
            definition = row["definition"]
            key = definition["identity"]["key"]
            if key in keys:
                if key in definitions:
                    raise ValueError("QUEST_CALLBACK_DUPLICATE_ITEM")
                definitions[key] = definition
    if set(definitions) != keys:
        raise ValueError("QUEST_CALLBACK_ITEM_MISSING")
    bindings = json.loads(
        (root / "imports/crystalserver/bindings/items.json").read_bytes()
    )["bindings"]
    import authored_static_item_constructors

    authored = json.loads(generated[authored_static_item_constructors.ADMISSIONS])
    bindings.extend(row["binding"] for row in authored["records"])
    raw, source_items = canonical_source_inputs(root)
    lion_keys = {
        f"oteryn:item.tibia.i{item}" for item in lion_trial_item_profiles.SOURCE_RECORDS
    }
    top_order_keys = {
        key
        for key in lion_keys
        if key in present
        and isinstance(present[key].get("attributes"), dict)
        and any(
            field in present[key]["attributes"]
            for field in ("always_on_top", "always_on_top_order")
        )
    }
    lion_records = lion_trial_item_profiles.records(
        root, raw, definitions, top_order_keys=top_order_keys
    )
    # QuickLoot may already have attached canonical navigation metadata. Keep
    # that optional owner in the expected record without borrowing its value
    # from the native row or changing the shape of newly admitted Lion Items.
    taxonomy_keys = {
        key
        for key in lion_records
        if key in present
        and isinstance(present[key].get("authoring"), dict)
        and "taxonomy" in present[key]["authoring"]
    }
    lion_taxonomy = {}
    if taxonomy_keys:
        taxonomy = json.loads((root / "content/items/taxonomy/items.json").read_bytes())
        for row in taxonomy["records"]:
            key = row["target"]["key"]
            if key in taxonomy_keys:
                if (
                    key in lion_taxonomy
                    or row["target"] != definitions[key]["identity"]
                ):
                    raise ValueError("LION_TRIAL_ITEM_TAXONOMY:" + key)
                lion_taxonomy[key] = row["source_taxonomy"]
        if lion_taxonomy.keys() != taxonomy_keys:
            raise ValueError(
                "LION_TRIAL_ITEM_TAXONOMY:"
                + ",".join(sorted(taxonomy_keys - lion_taxonomy.keys()))
            )
    import quests_2_emperor_item_profiles

    source_packet = json.loads(
        (root / quests_2_emperor_item_profiles.PATH).read_bytes()
    )
    import authored_quest_item_custody

    # Qualify the existing map-only Twinkiller parchment for inventory custody.
    text_carrier = "oteryn:item.tibia.i2835"
    tracing_ground_only = {
        key
        for key in authored_keys & EXPLORER_TRACING_SHEETS & present.keys()
        if not present[key]["admission"]["materializable"]
    }
    require_custody = (
        (authored_keys - present.keys())
        | tracing_ground_only
        | {text_carrier}
        | ECTOPLASM_BUCKETS
    )
    missing_authored = [
        definitions[key] for key in sorted(require_custody) if key in definitions
    ]
    custody_inputs = (
        authored_quest_item_custody.qualification_inputs(root, missing_authored, raw)
        if missing_authored
        else None
    )
    for key, definition in sorted(definitions.items()):
        if key in lion_records:
            record = lion_records[key]
            if key in present:
                if key in lion_taxonomy:
                    record["authoring"]["taxonomy"] = copy.deepcopy(lion_taxonomy[key])
                if present[key] != record:
                    before = (
                        json.dumps(
                            present[key], ensure_ascii=False, sort_keys=True, indent=2
                        )
                        + "\n"
                    ).splitlines(keepends=True)
                    after = (
                        json.dumps(record, ensure_ascii=False, sort_keys=True, indent=2)
                        + "\n"
                    ).splitlines(keepends=True)
                    difference = "".join(
                        difflib.unified_diff(
                            before,
                            after,
                            fromfile="existing/" + key,
                            tofile="qualified/" + key,
                            n=max(len(before), len(after)),
                        )
                    )
                    raise ValueError(
                        "LION_TRIAL_NATIVE_PROFILE_DRIFT:" + key + "\n" + difference
                    )
            else:
                document["records"].append(record)
            continue
        # These exact source-qualified Items retain their canonical identity;
        # this is not a general bypass for an unqualified native record.
        definition = quests_2_emperor_item_profiles.callback_definition(
            source_packet, present.get(key), definition, root
        )
        import questpc8_nail_custody

        definition = questpc8_nail_custody.callback_definition(
            root, present.get(key), definition
        )
        if key in {
            f"oteryn:item.tibia.i{item}"
            for item in container_native.CHARGED_QUEST_CLAIMS.values()
        }:
            qualified = container_native.native_charge_item(
                definition, present.get(key)
            )
            if qualified is definition:
                raise ValueError(f"QUEST_CALLBACK_ITEM_NOT_ADMITTED: {key}")
            definition = qualified
        if key == "oteryn:item.tibia.i2874":
            # Only an agreeing, already-admitted native empty-vial profile closes this hold.
            definition = container_native.native_water_vial(
                definition, present.get(key)
            )
        identity = definition["identity"]
        if key in ECTOPLASM_BUCKETS:
            # The captured buckets expire without a decay target. Check the
            # same source deadline on first admission and on provider replay.
            profile = authored_quest_item_custody.qualify(
                root, definition, raw, terminal_expiry=True, _inputs=custody_inputs
            )
            if key in present:
                record = present[key]
                authored_quest_item_custody.reuse_existing(definition, record, bindings)
                if record["semantics"]["temporal"] != profile["semantics"]["temporal"]:
                    raise ValueError(f"DREAM_COURTS_BUCKET_EXPIRY_DRIFT:{key}")
            else:
                document["records"].append(profile)
            continue
        if key == MOLTEN_GOLD:
            # The exchange starts the absolute deadline at mint, like the ice sample.
            node = next(item for item in source_items if item.get("id") == "12804")
            fields = {
                attr.get("key"): attr.get("value") for attr in node.findall("attribute")
            }
            if (fields.get("duration"), fields.get("decayTo")) != ("36000", "0"):
                raise ValueError("CYCLOPS_MOLTEN_GOLD_EXPIRY")
            temporal = {
                "state": "KNOWN",
                "value": {
                    "consumption_mode": writing.known("DURABLE_ABSOLUTE_DEADLINE"),
                    "duration": writing.known(36000000),
                    "stop_duration": writing.known(False),
                    "decay_target": {"state": "NOT_APPLICABLE"},
                },
            }
            if key in present:
                record = present[key]
                authored_quest_item_custody.reuse_existing(definition, record, bindings)
                if record["semantics"]["temporal"] != temporal:
                    raise ValueError("CYCLOPS_MOLTEN_GOLD_EXPIRY_DRIFT")
                continue
            profile = authored_quest_item_custody.qualify(
                root, definition, raw, terminal_expiry=True, _inputs=custody_inputs
            )
            profile["semantics"]["temporal"] = temporal
            document["records"].append(profile)
            continue
        if key in authored_keys and key not in present:
            import authored_quest_timed_custody

            exact = [binding for binding in bindings if binding["target"] == identity]
            if len(exact) != 1 or exact[0]["disposition"] != "EXACT":
                raise ValueError("AUTHORED_TIMED_EXACT_BINDING")
            expiry = authored_quest_timed_custody.source_expiry(
                raw, int(exact[0]["external_id"])
            )
            if expiry is not None:
                profile, _ = authored_quest_timed_custody.qualify(
                    root, definition, raw, authored_callbacks, _inputs=custody_inputs
                )
                document["records"].append(profile)
                continue
        if (
            key == text_carrier
            and key in present
            and not present[key]["admission"]["materializable"]
        ):
            profile = authored_quest_item_custody.qualify(
                root, definition, raw, _inputs=custody_inputs
            )
            existing = present[key]
            existing["admission"] = profile["admission"]
            for group in ("physical", "stack", "container"):
                existing["semantics"][group] = profile["semantics"][group]
            continue
        if (
            (key in authored_keys or key == text_carrier)
            and not definition["materializable"]
            and definition["stack_class"] == "Unknown"
        ):
            import authored_quest_item_custody

            existing = present.get(key)
            if key in EXPLORER_SAMPLE_WEIGHTS:
                donor_definition = explorer_sample_definition(definition)
                # Fresh qualification uses the Crystal donor. A published profile
                # may already have the canonical Global weight from the registrar.
                physical = (existing or {}).get("semantics", {}).get("physical", {})
                canonical_weight = definition["semantics"]["physical"]["value"]["weight"]
                if physical.get("value", {}).get("weight") != canonical_weight:
                    definition = donor_definition
            if existing is not None and key not in tracing_ground_only:
                authored_quest_item_custody.reuse_existing(
                    definition, existing, bindings
                )
                continue
            profile = authored_quest_item_custody.qualify(
                root, definition, raw, _inputs=custody_inputs
            )
            if key in present:
                previous = present[key]
                # The earlier writable Item owner has already checked the exact
                # Crystal text policy. Retain it with the upgraded physical custody.
                profile["semantics"]["readable_writeable"] = copy.deepcopy(
                    previous["semantics"]["readable_writeable"]
                )
                if (
                    previous["admission"]["materializable"]
                    or previous["admission"]["legal_destinations"] != ["Ground"]
                    or previous["production_definition"]
                    != profile["production_definition"]
                    or previous["production_binding"] != profile["production_binding"]
                ):
                    raise ValueError("EXPLORER_TRACING_SHEET_ADMISSION_DRIFT:" + key)
                document["records"].remove(previous)
            document["records"].append(profile)
            continue
        matches = [binding for binding in bindings if binding["target"] == identity]
        if (
            not definition["materializable"]
            or definition["stack_class"] not in ("StackCapable", "NonStackable")
            or len(matches) != 1
            or matches[0]["disposition"] != "EXACT"
        ):
            raise ValueError(f"QUEST_CALLBACK_ITEM_NOT_ADMITTED: {key}")
        physical = definition["semantics"]["physical"]
        if physical["state"] != "KNOWN" or any(
            physical["value"][field] != {"state": "KNOWN", "value": True}
            for field in ("movable", "pickupable")
        ):
            raise ValueError("QUEST_CALLBACK_ITEM_NOT_PORTABLE")
        if key == "oteryn:item.tibia.i2992" and key not in present:
            # Goblin Temple reuses the seasonal owner's existing Snowball.
            # Preserve its complete equipment/weapon facts before this pass.
            import seasonal_item_profiles as seasonal

            packet = json.loads((root / seasonal.PATH).read_bytes())
            if (
                packet["schema"] != "OTERYN_SEASONAL_ITEM_PROFILES/v1"
                or packet["crystal_commit"] != seasonal.PIN
                or len(packet["records"]) != len(seasonal.IDS)
                or {
                    r["production_definition"]["production_key"]
                    for r in packet["records"]
                }
                != {f"oteryn:item.tibia.i{i}" for i in seasonal.IDS}
            ):
                raise ValueError("GOBLIN_SNOWBALL_SOURCE_DRIFT")
            candidates = [
                r
                for r in packet["records"]
                if r["production_definition"]["production_key"] == key
            ]
            if len(candidates) != 1:
                raise ValueError("GOBLIN_SNOWBALL_SOURCE_ITEM")
            present[key] = copy.deepcopy(candidates[0])
            document["records"].append(present[key])
        if key == "oteryn:item.tibia.i2955" and key not in present:
            # Fanfare already belongs to the retained House provider. Seed its
            # exact source profile before this earlier callback pass can create
            # a poorer canonical-only record that would shadow that owner.
            import house_decoration_actions as house

            packet = json.loads((root / house.PROFILES).read_bytes())
            if (
                packet["schema"] != "OTERYN_HOUSE_DECORATION_PROFILES/v1"
                or packet["crystal_commit"] != house.PIN
                or packet["canary_commit"] != house.CANARY
                or packet["catalogue_sha256"]
                != hashlib.sha256((root / house.CATALOGUE).read_bytes()).hexdigest()
            ):
                raise ValueError("FANFARE_NATIVE_SOURCE_DRIFT")
            candidates = [
                row
                for row in packet["records"]
                if row["production_definition"]["production_key"] == key
            ]
            if len(candidates) != 1:
                raise ValueError("FANFARE_NATIVE_SOURCE_ITEM")
            present[key] = copy.deepcopy(candidates[0])
            document["records"].append(present[key])
        if key in present:
            record = present[key]
            complete_native_stack(root, record, definition, matches[0])
        else:
            record = canonical_native_profile(root, definition, matches, source_items)
            document["records"].append(record)
        if key == ICE_SAMPLE:
            source_id = matches[0]["external_id"]
            expiry = [
                field
                for item in source_items
                if item.get("id") == source_id
                for field in item.findall("attribute")
                if field.get("key") in ("duration", "decayTo", "stopduration")
            ]
            fields = {field.get("key"): field.get("value") for field in expiry}
            duration = record["semantics"]["temporal"].get("value", {}).get("duration")
            if (
                len(expiry) != 2
                or fields.keys() != {"duration", "decayTo"}
                or fields["decayTo"] != "0"
                or duration
                != {"state": "KNOWN", "value": 1000 * int(fields["duration"])}
            ):
                raise ValueError("EXPLORER_ICE_SAMPLE_EXPIRY_DRIFT")
            record["semantics"]["temporal"] = {
                "state": "KNOWN",
                "value": {
                    "consumption_mode": {
                        "state": "KNOWN",
                        "value": "DURABLE_ABSOLUTE_DEADLINE",
                    },
                    "duration": duration,
                    "stop_duration": {"state": "KNOWN", "value": False},
                    "decay_target": {"state": "NOT_APPLICABLE"},
                },
            }
        if key == "oteryn:item.tibia.i2969":
            # A Prisoner's numbered reward uses the ordinary NPC MINT owner,
            # which requires an explicit Key type. Fill the unknown field from
            # the pinned Item XML without changing custody or stack policy.
            source_id = matches[0]["external_id"]
            types = [
                field.get("value")
                for item in source_items
                if item.get("id") == source_id
                for field in item.findall("attribute")
                if field.get("key") == "type"
            ]
            semantics = record["semantics"]
            known_key = {"state": "KNOWN", "value": "KEY"}
            classification = semantics["classification"]
            if (
                source_id != "2969"
                or types != ["key"]
                or (
                    classification != {"state": "UNKNOWN"}
                    and classification.get("value", {}).get("item_type") != known_key
                )
            ):
                raise ValueError("MAD_MAGE_PRISONER_KEY_SOURCE_DRIFT")
            if classification == {"state": "UNKNOWN"}:
                semantics["classification"] = {
                    "state": "KNOWN",
                    "value": {
                        "item_type": known_key,
                        "capabilities": {"state": "UNKNOWN"},
                    },
                }
    for record in document["records"]:
        key = record["production_definition"]["production_key"]
        numbered = key.removeprefix("oteryn:item.tibia.i")
        if numbered in NUMBERED_KEYS:
            complete_numbered_key(record, numbered, source_items)
    complete_feyrist_light_equip(document, source_items)
    write_provider(generated, profile_path, manifest_path, order, canonical, document)


def write_provider(generated, profile_path, manifest_path, order, canonical, document):
    document["records"].sort(key=order)
    raw = encode_native_profile(document)
    generated[profile_path] = raw
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(raw).hexdigest()
    generated[manifest_path] = canonical(manifest)

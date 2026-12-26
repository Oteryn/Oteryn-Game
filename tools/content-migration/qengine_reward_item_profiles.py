"""Qualify the physical Items required by shared quest exchanges.

Uses the existing native source importer and exact canonical identity bindings.
Known canonical facts win. No use effect, subtype or custom script is
inferred; the selected corpse chain retains its exact source timers, and the canonical Item admission records remain unchanged.
"""

import copy
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(ROOT / "tools/content-schema/native-gameplay"))
import build_source_item_profiles as source
import grizzly_shop_profiles as accepted

sys.path.insert(0, str(ROOT / "tools/content-schema/quest-authoring"))
import m07_lion_flower_profile as lion_flower
import qmech_m39
import q115_dream_warden
import questl2_ready

IDS = {
    27263,
    27264,
    27265,
    27266,
    27267,
    27268,
    27269,
    21897,
    21898,
    21899,
    21901,
    21902,
    21905,
    21906,
    30168,
    30169,
    37002,
    37003,
    768,
    769,
    770,
    3723,
    15698,
    16103,
    16165,
    16167,
    16242,
    12517,
    12413,
    16128,
    16129,
    20275,
    20276,
    5903,
    5947,
    133,
    139,
    875,
    3244,
    9041,
    10198,
    10199,
    11700,
    11701,
    4867,
    5886,
    5924,
    5937,
    5938,
    5939,
    5940,
    5921,
    6107,
    5945,
    7289,
    6099,
    6100,
    6101,
    6102,
    6126,
    12599,
    12601,
    12803,
    22516,
    22721,
    28792,
    28793,
}
# Lower Spike parcels must be portable and stackable for the four outpost deliveries.
IDS.update({19203, 19205, 19206, 19219})
# Zizzle hands out the dream potion and the sheet bearing the dragon's word.
IDS |= {11372, 11426}
IDS |= q115_dream_warden.ITEM_IDS
# Chester hands out the suspicious signet ring for the Coldfinger mission.
IDS |= {349}
# Knightwatch leader confirmations grant these two shields alongside the documents.
IDS |= {6390, 6432}
# Ferumbras chest: the Rift Tapestry and Teddy need portable reward custody.
IDS |= {22731, 22775}
# Ferumbras' Ascension blood well: the dug-up signet ring is carried to the fount.
IDS |= {22170}
# Demons Lullaby carried infant and the seven return dolls.
IDS |= {12178, 12575, 12576, 12577, 12578, 30362, 30363, 30364}
# M51 arena trophy custody is qualified from the same pinned physical sources.
CUSTODY_PROMOTIONS = {5805, 5806}
CUSTODY_PROMOTION_KEYS = {f"oteryn:item.tibia.i{item}" for item in CUSTODY_PROMOTIONS}
# Closed source qualification admits zero speed only for these three native Items.
SOURCE_KNOWN_SPEED_IDS = frozenset({2833, 5805, 5806})
# Rottin Wood: carried hammer, handcrafted ribbon and rabbit's foot lucky charm.
IDS |= {3460, 12171, 12173}
# The merchant nets are carried; the rare Lucky Loop reward is a hunting horn.
IDS |= {12186, 12260}
# M12 selected daily harvest: existing Juicy Roots identity, exact portable facts.
IDS |= {21291}
# Captain Haba sells the portable bait consumed at the Sea Serpent crane.
IDS |= {939}
# Black Bert sells the source-priced portable Dust of Arthei.
IDS |= {8720}
# Storkus takes stackable lord tokens and grants a portable Vampire Doll.
IDS |= {8191, 8192}
# The Pale Count's reward table closes as a whole, including its other yields.
IDS |= {18935, 18936, 19373, 19374}
# M13: source-pinned carried Guardcatcher and each Perfume Gatherer stage.
IDS |= {17669, 17670, 17672, 17673, 17674, 17675, 7253}
# M13: native Slug corpse closure; Ground-only source durations remain authoritative.
CORPSE_IDS = {12526, 12533, 12534, 12535}
# Crystal 201189f items.xml:23650-23670,24971-24984,25034-25045.
# The retained Canary Item facts agree on custody and each corpse timer.
SHADOWS_CORPSES = {8887, 8888, 8889, 8890}
CORPSE_IDS |= SHADOWS_CORPSES
IDS |= CORPSE_IDS | {9233, 9235, 9249, 9251}
# Retain questpc4's qualified native offerings and source tool through this owner.
IDS |= {3537, 3543, 3587, 3589, 3590, 3593, 11544}
# M36: exact Rock Steady collection hand-ins from the pinned NPC source.
IDS |= {14021, 14022, 14023}
# Vascalir's source-authored mission 11 grants this ordinary flask with 3054.
IDS |= {12785}
# QN4 Cursed Crystal actions_MedusaOil.lua:2-4 uses these plain carried ingredients.
IDS |= {21504, 21505, 21506, 21507, 9106}
# Padreia's vermin poison and Boozer's empty and filled quest bottles.
IDS |= {135, 136, 138}
# M56: exact carried Molten Wax consumption through the existing quest input owner.
IDS |= {9106}
# Crystal 201189f8 Forgotten Knowledge consumes the Thorn Knight's Forbidden Fruit.
IDS |= {24966}
# QN3 Gnomus measurement report (Crystal 201189f gnomus.lua:88-97) grants this jar.
IDS |= {27654}
# Dark Trails: Jondrin grants the carried necrometer (Crystal 9f5a72c jondrin.lua:66-70).
IDS |= {21124}
# Crystal 201189f Spike, Bigfoot and Dangerous Depths daily tools and packages.
# The retained client/Canary physical rows agree with the donor item weights.
IDS |= {
    15703,
    15801,
    15802,
    19203,
    19204,
    19205,
    19206,
    19207,
    19214,
    19216,
    19218,
    19219,
    27307,
    27308,
}
IDS |= qmech_m39.ITEMS
# Rotem Valos hands out the carried Adventurer's Map for Cartography 101.
IDS |= {22107}
IDS |= {21504, 21505}
# Lion trials: exact holy-water vessel plus separately qualified one-hour flower duration.
IDS |= {21466, 21389}
# M07 retained Realm key and source bricklayers kit for the assigned repair stages.
IDS |= {14682, 7785}
# Wind-Up Key portable custody, matching the Global item definition and client flags.
IDS |= {37397}
# M07 deterministic siege burning uses the existing Fire Bug as a retained tool.
IDS |= {5467}
# Tower Defence delivers the Watchtower parcel; Troll Sabotage exchanges Jerom's
# family necklace for the Elvenhair Rope through the existing NPC custody owner.
IDS |= {140, 646, 7754}
# M07 Too Hot cleaning, column and floor-repair tools from the same pinned source.
IDS |= {36543, 36544, 36545}
# ENGNPC2: the registered Goblin Merchant Slug and Rotworm exchanges consume
# a gatherer and mint its next variant. Only physical custody is qualified
# here; the exact corpse/live-target callbacks remain the use authority.
IDS |= {17670, 17672, 17673, 17674}
# Rafzan supplies this plain quest bow; capture policy remains a separate owner.
IDS |= {17669}
# Siflind grants one plain paint vial; the World owner controls its use.
IDS |= {7253}
# M22: Star Herb and Antlers already have native owners; qualify only the missing Talisman.
IDS |= {22008}
# M01c Fanfare: copper key is numbered by the existing key MINT owner.
IDS |= {2973}
# Ghostsilver Lantern checks for this carried old silver key.
IDS |= {23733}
# Hunter Outfits: the four source music sheets are dropped by cultists and used
# from carried custody to learn their respective verses.
IDS |= {6087, 6088, 6089, 6090}
# M01c Grimvale: harvested blossoms, distinct from either planted nightshade.
IDS |= {22082}
# M01c Stampede: Terrified Elephant drops Tusk Shield in Crystal 201189f8
# (data-global/monster/mammals/terrified_elephant.lua:86). Keep canonical defense 36.
IDS |= {3443}
# M44: source flower harvest and the two remaining native pagoda offerings.
IDS |= {21389, 21466}
# Galthen's tree mints a portable satchel with the artefact box inside it.
IDS |= {36810, 36813}
IDS |= questl2_ready.ITEMS
# Crystal 201189f8 Explorer Society tools and terminal backpack. The callback
# provider owns the timed sample and filled sample weights, and the corpse
# provider owns the Ground-only butterfly decay chain.
EXPLORER_ITEMS = {4834, 4844, 4845, 4847, 4863, 4872, 9605}
EXPLORER_PROPS = {3874, 4055, 4994}
IDS |= EXPLORER_ITEMS | EXPLORER_PROPS

# Already present in main f5b584ef1's native provider; the existing cohort
# cardinality includes these six shells, even when a source fact is refined.
PREVIOUSLY_COUNTED_IDS = {3029, 3035, 3205, 3212, 3234, 3607}
# Reused from qengine2 5a6de28c1. Tereban's fixed eight source materials use
# the same physical qualifier; XML item type never activates a USE/teleport rule.
SIDE_IDS = (
    {
        133,
        139,
        875,
        3244,
        9041,
        10198,
        10199,
        11700,
        11701,
        12599,
        12601,
        12803,
        19083,
        19151,
        21897,
        22074,
        22082,
        22516,
        22721,
        23986,
        27565,
        28792,
        28793,
        3560,
        5941,
        5886,
    }
    | set(range(11545, 11553))
    | {
        768,
        769,
        770,
        16128,
        16129,
        133,
        4867,
        12803,
        37002,
        37003,
        3723,
        139,
        5903,
        5921,
        5924,
        16165,
        16167,
        3244,
        5937,
        5938,
        20275,
        20276,
        11700,
        11701,
        5939,
        5940,
        5945,
        12599,
        5947,
        12601,
        22721,
        9041,
        15698,
        6099,
        6100,
        6101,
        10198,
        10199,
        30168,
        30169,
        6102,
        6107,
        28793,
        12517,
        16103,
        875,
        6126,
        16242,
        22516,
        28792,
        7289,
        12413,
        5886,
    }
)
SIDE_IDS |= {
    17668,
    17669,
    17670,
    17671,
    17672,
    17673,
    17674,
    17675,
    17676,
    3120,
}  # Rafzan's five source-priced portable tools.
# Bushwhacking scenery is Ground-only; the wave owner schedules removal.
MERCHANT_SCENERY = {12187, 12189}
STATIC_IDS = MERCHANT_SCENERY | {
    5858,  # Arito's placed scimitar.
    7181,  # Arito's opened cave entrance.
    8995,
    7845,  # Crystal Brotherhood lever 3047 creates immovable lava.
    8996,
    9527,
    17677,
    17678,
    17679,
    17680,
    17681,
    21573,
    23163,
    32173,
    32537,
}
SIDE_IDS |= STATIC_IDS | {
    3114,
    3456,
    3661,
    32197,
    32225,
    32226,
    32227,
    32228,
    32582,
    32583,
    32584,
    32585,
    32602,
    32757,
}
SIDE_IDS |= {3537, 3543, 3587, 3589, 3590, 3593, 11544}

# Crystal 201189f Jorge (jorge.lua:60-97) and Jean Pierre's upstairs books.
COOKBOOK_IDS = {9093, 11541}
JORGE_REPLICA_IDS = {
    19150,
    19151,
    19152,
    19153,
    19154,
    19155,
    19156,
    22026,
    22027,
    22028,
    23676,
    23677,
    23678,
    23679,
    23680,
    23681,
    23682,
    23683,
    25979,
    25980,
    25981,
    25982,
    28894,
    28895,
    28896,
    28897,
    31265,
    31266,
    31267,
    31268,
    34210,
    37058,
    37059,
    37060,
    43510,
    43511,
    43517,
}
# Source corpse stages for the active Silver Raid Token bosses. The three
# dead-wasp stages also support carried custody in the pinned appearances.
RAID_CORPSE_IDS = {
    5989,
    *range(7282, 7286),
    *range(7320, 7324),
    *range(18118, 18122),
    *range(18262, 18266),
    *range(18970, 18986),
}
WILLI_WASP_DECAY = {4080, 4081, 4082}
RAID_LOOT_IDS = {
    6300,
    7459,
    8044,
    19356,
    19357,
    19361,
    19362,
    19363,
    19365,
    19366,
    19369,
    19371,
    19391,
}
IDS |= (
    COOKBOOK_IDS
    | JORGE_REPLICA_IDS
    | RAID_CORPSE_IDS
    | WILLI_WASP_DECAY
    | RAID_LOOT_IDS
)
# Wrath Mission 5 provisions use the matching Crystal and Canary physical facts.
IDS |= {10218, 10247}

# Existing Dworc and Merlkin loot yields require portable native custody.
IDS |= {3348, 3403}
IDS |= SIDE_IDS
# Ruprecht's items, existing exchange currencies, and already admitted charged
# variants retain their native owners. These are the missing portable identities.
TOKEN_EXCHANGE_ITEMS = {
    8191,
    8192,
    16094,
    16099,
    16101,
    16104,
    16105,
    16106,
    16107,
    16109,
    16110,
    16111,
    16112,
    16116,
    16153,
    16154,
    19150,
    19152,
    19153,
    19154,
    19155,
    19156,
    22026,
    22027,
    22028,
    23676,
    23677,
    23678,
    23679,
    23680,
    23681,
    23682,
    23683,
    25979,
    25980,
    25981,
    25982,
    28894,
    28895,
    28896,
    28897,
    29428,
    29429,
    30342,
    30344,
    30401,
    30403,
    31265,
    31266,
    31267,
    31268,
    31557,
    31621,
    32621,
    32636,
    34210,
    37058,
    37059,
    37060,
    39179,
    39182,
    39185,
    39187,
    39188,
    39233,
    39235,
    43510,
    43511,
    43517,
}
# Charged jewelry minted by Cledwyn and its worn views from pinned items.xml.
CLEDWYN_WORN = {
    30345: 30344,
    30343: 30342,
    31616: 31557,
    30402: 30403,
    32635: 32621,
    50148: 50147,
    50155: 50154,
    39178: 39177,
    39181: 39180,
    39184: 39183,
    39234: 39233,
}
TOKEN_EXCHANGE_ITEMS.update({50149, 50156})
TOKEN_EXCHANGE_ITEMS.update(CLEDWYN_WORN)
TOKEN_EXCHANGE_ITEMS.update(CLEDWYN_WORN.values())
IDS |= TOKEN_EXCHANGE_ITEMS
PROOF = "tools/content-schema/native-gameplay/qengine-reward-item-profiles.json"
PROFILE = "content/items/definitions/spell-native-profiles.json"
XML = "imports/canary/items-xml/items.xml"
XML_SHA = "1cf2992cdd7cc5b97bcf930b8c89676ec1627170008e995fd2576110e26022f2"
CLIENT_SHA = "2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2"
CLIENT = f"content/assets/files/appearances-{CLIENT_SHA}.dat"

# Reviewed Wiki weights in hundredths of an oz and client stack classes.
# See t3-taming-item-evidence.md for the two wiki and donor citations.
TAMING_CUSTODY = {
    12519: (200, "NonStackable"),
    12547: (200, "NonStackable"),
    12550: (200, "NonStackable"),
    14143: (200, "StackCapable"),
    17858: (200, "NonStackable"),
    19136: (200, "NonStackable"),
    21439: (200, "NonStackable"),
    31576: (3400, "NonStackable"),
    39548: (100, "NonStackable"),
}


# (Accepted canonical weight, retained source weight).
CANONICAL_WEIGHTS = {
    50147: (80, 85),
    50148: (80, 85),
    50149: (80, 85),
    10218: (510, 509),
    10247: (8000, 7500),
    32636: (90, 80),
    39187: (70, 0),
    19361: (150, 850),
    19371: (1700, 170),
    22107: (200, 240),
    23677: (2700, 200),
    # Crystal ordinary loot uses this same physical-profile admission path.
    23729: (10, 0),
    # Both TibiaWiki observations and the canonical Regalia row give 34.00 oz.
    31576: (3400, 850),
    36706: (100, 30),
    32228: (20, 250),
    34210: (6660, 6659),
}


def qualify_ethereal_decay(semantics):
    # Crystal 201189f8 data/items/items.xml, id 50148. The timed owner checks
    # that the DECAY transform agrees with the discharged item's temporal target.
    targets = semantics["use_transform"]["value"]["targets"]
    (decay,) = [
        entry["target"]["value"] for entry in targets if entry["kind"] == "DECAY"
    ]
    if decay["key"] not in {"oteryn:item.tibia.i39182", "oteryn:item.tibia.i50149"}:
        raise ValueError("CLEDWYN_ETHEREAL_DECAY_SOURCE_DRIFT")
    decay["key"] = "oteryn:item.tibia.i50149"


def reconcile_canonical_physical(item_id, definition, record):
    if item_id not in CANONICAL_WEIGHTS:
        return
    # Preserve the canonical Item weight across the portable-custody admission.
    canonical_weight, donor_weight = CANONICAL_WEIGHTS[item_id]
    known = lambda value: {"state": "KNOWN", "value": value}
    canonical = definition["semantics"]["physical"]["value"]["weight"]
    donor = record["semantics"]["physical"]["value"]["weight"]
    if canonical != known(canonical_weight) or donor != known(donor_weight):
        raise ValueError(f"QENGINE_REWARD_ITEM_WEIGHT_DECISION_DRIFT:{item_id}")
    record["semantics"]["physical"]["value"]["weight"] = canonical.copy()


def reconcile_active_physical(existing, record):
    key = record["production_definition"]["production_key"]
    external_id = record["production_binding"]["external_id"]
    if not external_id.isdecimal() or int(external_id) not in CANONICAL_WEIGHTS:
        return
    canonical_weight, donor_weight = CANONICAL_WEIGHTS[int(external_id)]
    known = lambda value: {"state": "KNOWN", "value": value}
    before = existing["semantics"]["physical"]["value"]["weight"]
    after = record["semantics"]["physical"]["value"]["weight"]
    if before not in (known(donor_weight), known(canonical_weight)) or after != known(
        canonical_weight
    ):
        raise ValueError(f"QENGINE_REWARD_ITEM_ACTIVE_WEIGHT_DRIFT:{key}")
    existing["semantics"]["physical"]["value"]["weight"] = after.copy()


def _source_known_speed(item_id, speed, prior=None):
    if item_id not in SOURCE_KNOWN_SPEED_IDS:
        return None
    if type(speed) is not int or speed != 0:
        raise ValueError("QENGINE_REWARD_ITEM_KNOWN_SPEED_SOURCE")
    previous = (
        prior.get("attributes", {}).get("speed_bonus") if prior is not None else None
    )
    if previous is not None and (type(previous) is not int or previous != speed):
        raise ValueError("QENGINE_REWARD_ITEM_NATIVE_CONFLICT:attributes.speed_bonus")
    return speed


def _known_speed_identity(record):
    definition = record.get("production_definition") or {}
    binding = record.get("production_binding") or {}
    binding_target = binding.get("target") or {}
    item_id = next(
        (
            item_id
            for item_id in SOURCE_KNOWN_SPEED_IDS
            if definition.get("production_key") == f"oteryn:item.tibia.i{item_id}"
            or binding.get("external_id") == str(item_id)
            or binding_target.get("key") == f"oteryn:item.tibia.i{item_id}"
        ),
        None,
    )
    if item_id is None:
        return None
    key = f"oteryn:item.tibia.i{item_id}"
    target = {"family": "Item", "key": key, "revision": "definition-r1"}
    if (
        definition
        != {"family": "Item", "production_key": key, "revision_ref": "definition-r1"}
        or binding.get("disposition") != "EXACT"
        or binding.get("external_id") != str(item_id)
        or binding.get("identity_namespace") != "ots/item_server_id"
        or binding.get("source_key") != "oteryn:source.crystalserver"
        or binding.get("source_revision") != "ff7ede593c69d4c658b382c97443e8155926924a"
        or binding.get("target") != target
    ):
        raise ValueError("QENGINE_REWARD_ITEM_NATIVE_CONFLICT:known_speed_identity")
    return item_id


def _admitted_known_speed(record, prior):
    item_id = _known_speed_identity(record)
    if item_id is None:
        return None
    if prior is not None:
        for field in ("production_definition", "production_binding"):
            if prior.get(field) != record[field]:
                raise ValueError("QENGINE_REWARD_ITEM_NATIVE_CONFLICT:" + field)
    return _source_known_speed(
        item_id, record.get("attributes", {}).get("speed_bonus"), prior
    )


def capture(root=ROOT, ids=None, *, item_ids=None, profile_bytes=None):
    if item_ids is not None:
        if ids is not None:
            raise ValueError("choose ids or item_ids")
        ids = item_ids
    selected_ids = IDS if ids is None else frozenset(ids)
    selected = selected_ids | CUSTODY_PROMOTIONS
    xml_raw = (root / XML).read_bytes()
    client_raw = (root / CLIENT).read_bytes()
    if (
        hashlib.sha256(xml_raw).hexdigest() != XML_SHA
        or hashlib.sha256(client_raw).hexdigest() != CLIENT_SHA
    ):
        raise ValueError("QENGINE_REWARD_ITEM_SOURCE_PIN")
    xml = source.xml_index(xml_raw)
    objects = source.engine_items.load_appearance_objects(client_raw)
    physical = {
        r["server_item_id"]: r for r in source.policies(client_raw, xml_raw, selected)
    }
    bindings = source.binding_index(
        (root / "imports/crystalserver/bindings/items.json").read_bytes()
    )
    keys = {f"oteryn:item.tibia.i{i}" for i in selected}
    definitions = {
        r["definition"]["identity"]["key"]: r["definition"]
        for path in sorted((root / "content/items/definitions").glob("items-*.json"))
        for r in json.loads(path.read_bytes())["records"]
        if r["definition"]["identity"]["key"] in keys
    }
    if definitions.keys() != keys:
        raise ValueError("QENGINE_REWARD_ITEM_CANONICAL_SET")
    if profile_bytes is None:
        profile_bytes = (root / PROFILE).read_bytes()
    admitted = {
        r["production_definition"]["production_key"]: r
        for r in json.loads(profile_bytes)["records"]
    }
    records = []
    ground_only_ids = STATIC_IDS | CORPSE_IDS | RAID_CORPSE_IDS | EXPLORER_PROPS
    timed = (
        CORPSE_IDS
        | RAID_CORPSE_IDS
        | WILLI_WASP_DECAY
        | MERCHANT_SCENERY
        | TOKEN_EXCHANGE_ITEMS
        | {4837, 6300}
    )
    for item_id in sorted(selected):
        node = xml[item_id]
        attributes = source.attrs(node)
        flower = lion_flower.admitted(item_id, attributes)
        temporal_keys = {
            "charges",
            "duration",
            "decayto",
            "stopduration",
        } & attributes.keys()
        if item_id == 17678:
            if {key: attributes[key] for key in temporal_keys} != {
                "duration": "240",
                "decayto": "17677",
            }:
                raise ValueError("QENGINE_REWARD_SMASHED_TRUNK_TIMER_DRIFT")
        elif not flower and item_id not in timed and temporal_keys:
            raise ValueError("QENGINE_REWARD_ITEM_INSTANCE_OWNER_REQUIRED")
        flags = objects[item_id]["flags"]
        if flags.get("flags.liquidcontainer") or flags.get("flags.liquidpool"):
            raise ValueError("QENGINE_REWARD_ITEM_FLUID_OWNER_REQUIRED")
        if item_id == 50148:
            # Crystal 201189f8 items.xml and Cledwyn's Ethereal Ring exchange
            # return the discharged Ethereal Ring, 50149, after three hours.
            node = copy.deepcopy(node)
            decay = next(row for row in node if row.get("key", "").lower() == "decayto")
            if decay.get("value") != "39182":
                raise ValueError("Canary Ethereal Ring expiry changed")
            decay.set("value", "50149")
        record = source.profile(
            item_id, node, objects[item_id], physical[item_id], bindings, None
        )
        known_speed = _source_known_speed(
            item_id,
            record["attributes"].get("speed_bonus"),
            admitted.get(f"oteryn:item.tibia.i{item_id}"),
        )
        definition = definitions[f"oteryn:item.tibia.i{item_id}"]
        reconcile_canonical_physical(item_id, definition, record)
        if item_id == 6300:
            # The canonical Death Ring has a 450-second equipped budget.
            record["semantics"]["temporal"] = copy.deepcopy(
                definition["semantics"]["temporal"]
            )
        if item_id in COOKBOOK_IDS:
            # Crystal's explicit cookbook actions grant read-only text. The
            # native literal inscription owner measures up to 4000 characters.
            known = lambda value: {"state": "KNOWN", "value": value}
            record["semantics"]["readable_writeable"] = known(
                {
                    "readable": known(True),
                    "writeable": known(False),
                    "distance_read": known(False),
                    "max_text_length": known(4000),
                    "write_once_target": {"state": "UNKNOWN"},
                }
            )
        if item_id in CLEDWYN_WORN:
            if int(attributes["transformdeequipto"]) != CLEDWYN_WORN[item_id]:
                raise ValueError(f"TOKEN_EXCHANGE_DEEQUIP_DRIFT:{item_id}")
            temporal = record["semantics"]["temporal"]["value"]
            temporal["consumption_mode"] = source.K("AUTHORITATIVE_ACTIVE_TIME_BUDGET")
            temporal["stop_duration"] = source.K(True)
        if item_id == 39187:
            # The donor mints the equipped variant, whose countdown is
            # suspended when it transforms to 39186 on unequip.
            temporal = record["semantics"]["temporal"]["value"]
            if attributes.get("transformdeequipto") != "39186":
                raise ValueError("TOKEN_EXCHANGE_ARBOREAL_TRANSFORM_DRIFT")
            temporal["consumption_mode"] = source.K("AUTHORITATIVE_ACTIVE_TIME_BUDGET")
            temporal["stop_duration"] = source.K(True)
        if flower:
            record = lion_flower.temporal(record, definition, accepted.known_conflict)
        # These exact Ground-only props and corpse stages have canonical
        # identity-only rows; their physical facts come from the pinned sources.
        ground_only = item_id in ground_only_ids
        identity_only = ground_only or item_id in WILLI_WASP_DECAY
        semantics = (
            definition.get("semantics") if identity_only else definition["semantics"]
        )
        if identity_only and (
            definition.get("kind") != "Item"
            or definition["identity"]["family"] != "Item"
        ):
            raise ValueError("QENGINE_REWARD_STATIC_IDENTITY")
        for group in ("physical", "stack", "container", "temporal"):
            if semantics is not None and accepted.known_conflict(
                semantics[group], record["semantics"][group]
            ):
                raise ValueError(
                    "QENGINE_REWARD_ITEM_CANONICAL_CONFLICT:"
                    + group
                    + ":"
                    + str(item_id)
                )
        if definition["stack_class"] not in (
            "Unknown",
            record["admission"]["stack_class"],
        ):
            raise ValueError("QENGINE_REWARD_ITEM_STACK_CONFLICT")
        expected_destinations = (
            ["Ground"] if ground_only else ["CharacterInventory", "Ground"]
        )
        if record["admission"]["legal_destinations"] != expected_destinations:
            raise ValueError("QENGINE_REWARD_ITEM_DESTINATION_DRIFT")
        if (
            item_id in STATIC_IDS
            and record["admission"]["stack_class"] != "NonStackable"
        ):
            raise ValueError("QENGINE_REWARD_STATIC_STACK_DRIFT")
        if semantics is not None:
            record["semantics"] = accepted.accepted_first(
                semantics, record["semantics"]
            )
        prior = admitted.get(f"oteryn:item.tibia.i{item_id}")
        # Cledwyn's worn definitions are owned by this capture. Replay their source
        # facts independently of any previously emitted native profile.
        if prior is not None and item_id not in CLEDWYN_WORN:
            refined = accepted.accepted_first(prior["semantics"], record["semantics"])
            record["semantics"] = (
                accepted.accepted_first(semantics, refined)
                if semantics is not None
                else refined
            )
            record["attributes"] = accepted.accepted_first(
                prior["attributes"], record["attributes"]
            )
            record["authoring"] = copy.deepcopy(prior["authoring"])
            # The proof and native admission share the same custody boundary:
            # physical qualification cannot invent an owner's unknown mechanic.
            import questpc7_physical_custody_join

            record = questpc7_physical_custody_join.observation(
                prior, record, accepted.accepted_first
            )
            if item_id == 3456:
                # The mining owner already has the pick's attributes. Preserve
                # its omitted defaults without discarding observed physical facts.
                record["attributes"] = {
                    key: value
                    for key, value in record["attributes"].items()
                    if key in prior["attributes"] or value is not None
                }
        # Older native profiles inferred a combat kind from the replica's equip slot.
        # Replay the canonical field so recapture cannot feed that inference back in.
        if item_id == 25982:
            record["semantics"]["weapon"]["value"]["weapon_type"] = copy.deepcopy(
                semantics["weapon"]["value"]["weapon_type"]
            )
        if item_id == 16094:
            patterns = record["semantics"]["equipment"]["value"]["patterns"]["value"]
            if (
                attributes != {"primarytype": "light sources", "weight": "1000"}
                or len(patterns) != 1
                or patterns[0]["primary_slot"] != {"state": "KNOWN", "value": "EXTRA"}
            ):
                raise ValueError("QENGINE_CRYSTAL_LAMP_EQUIP_SOURCE_DRIFT")
            for field, value in (("level", 0), ("vocations", [])):
                wanted = {"state": "KNOWN", "value": value}
                if patterns[0][field]["state"] == "UNKNOWN":
                    patterns[0][field] = wanted
                elif patterns[0][field] != wanted:
                    raise ValueError(f"QENGINE_CRYSTAL_LAMP_EQUIP_CONFLICT:{field}")
        if item_id == 50148:
            qualify_ethereal_decay(record["semantics"])
        if known_speed is not None:
            record["attributes"]["speed_bonus"] = known_speed
        records.append(record)
    records = source.bind_profiles(
        {"schema": "OTERYN_NATIVE_ITEM_PROFILES/v1", "records": records},
        bindings,
        selected,
    )["records"]
    # The worn Cledwyn rows are built from the donor alone, so they need the
    # Global client modifiers that the native profiles already carry.
    from import_cyclopedia_global import load_capture
    from native_item_consumer_facts import complete_client_modifiers

    complete_client_modifiers(
        [
            record
            for record in records
            if int(record["production_binding"]["external_id"]) in CLEDWYN_WORN
        ],
        load_capture(root),
    )
    return {
        "schema": "OTERYN_QENGINE_REWARD_ITEM_PROFILES/v1",
        "producer": "tools/content-migration/qengine_reward_item_profiles.py",
        "sources": [
            {
                "path": XML,
                "revision": "47dfd51f45280a59a1d3e50ba7edd573d7234446",
                "sha256": XML_SHA,
            },
            {"path": CLIENT, "sha256": CLIENT_SHA},
        ],
        "scope": "Source-qualified portable quest custody, fixed Ground-only props and exact source corpse timers; no custom use or script activation.",
        "records": [
            r
            for r in records
            if int(r["production_binding"]["external_id"]) in selected_ids
        ],
        "custody_promotions": [
            r
            for r in records
            if int(r["production_binding"]["external_id"]) in CUSTODY_PROMOTIONS
        ],
    }


def reconcile(existing, observed):
    """Join pinned physical facts without replacing an established owner's identity."""
    # Only these two formerly Ground-only trophies are promoted, and only to
    # the exact portable facts captured above. No identity, use or text owner changes.
    key = existing.get("production_definition", {}).get("production_key")
    old_custody = {
        "materializable": False,
        "stack_class": "NonStackable",
        "legal_destinations": ["Ground"],
    }
    portable = {
        "materializable": True,
        "stack_class": "NonStackable",
        "legal_destinations": ["CharacterInventory", "Ground"],
    }
    if (
        key in CUSTODY_PROMOTION_KEYS
        and existing.get("admission") == old_custody
        and observed.get("admission") == portable
    ):
        existing = dict(existing, admission=portable)
    for field in ("production_definition", "production_binding", "admission"):
        if existing.get(field) != observed.get(field):
            raise ValueError("QENGINE_REWARD_ITEM_NATIVE_CONFLICT:" + field)
    merged = dict(existing)
    semantics = accepted.accepted_first(existing["semantics"], observed["semantics"])
    if accepted.known_conflict(
        existing["semantics"], semantics
    ) or accepted.known_conflict(observed["semantics"], semantics):
        raise ValueError("QENGINE_REWARD_ITEM_NATIVE_CONFLICT:semantics")
    merged["semantics"] = {
        field: value
        for field, value in semantics.items()
        if field in existing["semantics"] or value != {"state": "UNKNOWN"}
    }
    attributes = dict(existing.get("attributes", {}))
    compact_attributes = {"field_condition", "field_replaceable", "rune_consumption"}
    for key, value in observed.get("attributes", {}).items():
        if key in compact_attributes and key not in attributes and value is None:
            continue
        previous = attributes.get(key)
        if previous is not None and value is not None and previous != value:
            raise ValueError("QENGINE_REWARD_ITEM_NATIVE_CONFLICT:attributes." + key)
        if previous is None:
            attributes[key] = value
    merged["attributes"] = attributes
    optional = {"production_binding_qualification"}
    if existing.keys() - optional != observed.keys() - optional:
        raise ValueError("QENGINE_REWARD_ITEM_NATIVE_CONFLICT:shape")
    identity_fields = (existing.keys() | observed.keys()) - {
        "authoring",
        "attributes",
        "semantics",
    }
    for key in identity_fields:
        if existing.get(key) != observed.get(key):
            raise ValueError("QENGINE_REWARD_ITEM_NATIVE_CONFLICT:" + key)
    from native_profile_composition import compact_item_profile

    # Requalifying a compact provider must preserve its existing encoding.
    if compact_item_profile(merged) == compact_item_profile(existing):
        return dict(existing)
    return merged


def capture_taming_custody(root):
    """Qualify the carried items for already authored single-item creature rules."""
    rules = json.loads((root / "content/cosmetics/taming-native.json").read_bytes())
    regalia = next(
        rule for rule in rules if rule["item_key"] == "oteryn:item.tibia.i31576"
    )
    if regalia.get("required_equipment") != "oteryn:item.tibia.i31369":
        raise ValueError("TAMING_REGALIA_MASK_REQUIREMENT_DRIFT")
    creature_items = {
        rule["item_key"]
        for rule in rules
        if rule["creature_key"] and len(rule.get("required_items", [])) <= 1
    }
    records = capture(root, ids=TAMING_CUSTODY)["records"]
    for record in records:
        item_id = int(record["production_binding"]["external_id"])
        weight, stack_class = TAMING_CUSTODY[item_id]
        if (
            record["production_definition"]["production_key"] not in creature_items
            or record["semantics"]["physical"]
            != source.K(
                {
                    "weight": source.K(weight),
                    "movable": source.K(True),
                    "pickupable": source.K(True),
                }
            )
            or record["admission"]
            != {
                "materializable": True,
                "stack_class": stack_class,
                "legal_destinations": ["CharacterInventory", "Ground"],
            }
        ):
            raise ValueError(f"TAMING_CUSTODY_SOURCE_DRIFT:{item_id}")
    return records


def admit(root, generated, profile_path, manifest_path, order, canonical):
    packet = capture(root)
    generated[PROOF] = (
        json.dumps(packet, ensure_ascii=False, indent=2) + "\n"
    ).encode()
    admit_records(
        root,
        generated,
        profile_path,
        manifest_path,
        order,
        canonical,
        packet["records"] + packet["custody_promotions"],
    )


def admit_records(
    root, generated, profile_path, manifest_path, order, canonical, records
):
    """Merge qualified physical profiles while preserving existing native owners."""
    document = json.loads(generated[profile_path])
    for existing in document["records"]:
        _known_speed_identity(existing)
    present = {
        r["production_definition"]["production_key"]: r for r in document["records"]
    }
    for record in records:
        key = record["production_definition"]["production_key"]
        known_speed = _admitted_known_speed(record, present.get(key))
        if key in present:
            prior = present[key]
            if (
                key in CUSTODY_PROMOTION_KEYS
                and "readable_writeable" in prior["semantics"]
            ):
                # The text owner retains an unresolved write-once target for these trophies.
                record = {
                    **record,
                    "semantics": {
                        **record["semantics"],
                        "readable_writeable": prior["semantics"]["readable_writeable"],
                    },
                }
            reconcile_active_physical(prior, record)
            inert = prior["admission"] == {
                "materializable": False,
                "stack_class": record["admission"]["stack_class"],
                "legal_destinations": ["Ground"],
            }
            if (
                inert
                and prior["production_definition"] == record["production_definition"]
                and accepted.accepted_first(prior["semantics"], record["semantics"])
                == record["semantics"]
            ):
                document["records"][document["records"].index(prior)] = record
                continue
            import questpc7_quest_item_reconcile

            questpc7_quest_item_reconcile.preserve(prior, record)
            import questpc7_physical_custody_join

            physical = questpc7_physical_custody_join.observation(
                prior, record, accepted.accepted_first
            )
            if known_speed is not None:
                physical["attributes"]["speed_bonus"] = known_speed
            merged = reconcile(prior, physical)
            present[key].clear()
            present[key].update(merged)
        else:
            document["records"].append(record)
    document["records"].sort(key=order)
    raw = (
        json.dumps(document, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        + "\n"
    ).encode()
    generated[profile_path] = raw
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(raw).hexdigest()
    # Ordinary native regeneration must retain the promoted Quest cosmetics
    # section instead of falling back to a manifest with no appearance owner.
    cosmetics = "cosmetics/outfits/native-cosmetics.json"
    cosmetics_raw = generated.get("content/" + cosmetics)
    if cosmetics_raw is None and (root / "content" / cosmetics).exists():
        cosmetics_raw = (root / "content" / cosmetics).read_bytes()
    if cosmetics_raw is not None:
        if manifest["schema"] in {
            f"OTERYN_NATIVE_GAMEPLAY_MANIFEST/v{i}" for i in range(1, 6)
        }:
            manifest["schema"] = "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v6"
        manifest["cosmetics"] = {
            "path": cosmetics,
            "sha256": hashlib.sha256(cosmetics_raw).hexdigest(),
        }
    generated[manifest_path] = canonical(manifest)


def taming_custody(root):
    from taming_cosmetics import native_taming

    actions = (
        root / "tools/content-schema/native-gameplay/item-cosmetic-actions-native.json"
    )
    rules = native_taming(root, json.loads(actions.read_bytes()))
    profiles = {
        row["production_definition"]["production_key"]: row["admission"]
        for row in json.loads((root / PROFILE).read_bytes())["records"]
    }
    objects = {
        row["identity"]["key"]: row["client_projection"]
        .get("value", {})
        .get("appearance_id")
        for path in (root / "content/world/objects").glob("objects-*.json")
        for row in json.loads(path.read_bytes())["records"]
    }
    placements = json.loads((root / "content/world/placements/index.json").read_bytes())
    palette = {
        row["source_item_id"]: row["key"]
        for row in placements["palette"]
        if not row.get("provisional")
    }
    by_source = {row["item_key"]: row for row in rules if row.get("target_item_key")}
    for source_id, target_id in ((12305, 12319), (12801, 12800)):
        key = f"oteryn:item.tibia.i{source_id}"
        target = f"oteryn:item.tibia.i{target_id}"
        admission = profiles[key]
        rule = by_source[key]
        if (
            not admission["materializable"]
            or admission["stack_class"] != "NonStackable"
            or "CharacterInventory" not in admission["legal_destinations"]
            or rule["target_item_key"] != target
            or objects.get(f"oteryn:world-object.tibia.i{target_id}") != target_id
            or palette.get(target_id) != target
            or rule.get("required_items")
            or not rule["break_item"]
            or not 0 < rule["chance"] < 100
            or not any(failure["action"] == 2 for failure in rule["failures"])
        ):
            raise ValueError(f"QENGINE_TAMING_ITEM_CUSTODY:{source_id}")
    return json.dumps(rules, ensure_ascii=False, indent=2) + "\n"


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--check-taming-custody", action="store_true")
    mode.add_argument("--write-taming-custody", action="store_true")
    args = parser.parse_args()
    if args.check_taming_custody or args.write_taming_custody:
        expected = taming_custody(ROOT)
        path = ROOT / "content/cosmetics/taming-native.json"
        if args.write_taming_custody:
            path.write_text(expected)
        elif path.read_text() != expected:
            raise SystemExit("QENGINE native taming rules are stale")
        print("Verified 2 world-machine taming custody pairs")
        if args.write_taming_custody:
            raise SystemExit(0)
    if args.check_taming_custody:
        records = capture_taming_custody(ROOT)
        profile_path, manifest_path = PROFILE, "content/spells.manifest.json"
        generated = {
            path: (ROOT / path).read_bytes() for path in (profile_path, manifest_path)
        }
        from import_spell_families import canonical_bytes
        from register_spell_families import provider_order

        admit_records(
            ROOT,
            generated,
            profile_path,
            manifest_path,
            provider_order,
            canonical_bytes,
            records,
        )
        emitted = {
            row["production_definition"]["production_key"]: row
            for row in json.loads(generated[profile_path])["records"]
        }
        for expected in records:
            key = expected["production_definition"]["production_key"]
            if emitted[key]["admission"] != expected["admission"]:
                raise SystemExit(f"Taming Item has no carried admission: {key}")
        print(f"Taming custody: verified {len(records)} native Item profiles")
        raise SystemExit(0)
    expected = json.dumps(capture(), ensure_ascii=False, indent=2) + "\n"
    path = ROOT / PROOF
    if args.check:
        if path.read_text() != expected:
            raise SystemExit("QENGINE reward source capture is stale")
    else:
        path.write_text(expected)

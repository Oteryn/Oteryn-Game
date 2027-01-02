"""Bind the chosen Bewitched contribution and source Raven Herb collection to World clocks."""

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = "content/quests/world-callbacks/qready1-clocks.json"
LANDMARK = "tools/content-schema/world-authoring/samples/qready1-clock-landmarks.json"
CAPTAIN = "oteryn:quest-callback/captain-iglues-left-chest"
CAULDRON = (32769, 32026, -8)
RAVEN = (33497, 32196, -7)
BEWITCHED = "oteryn:quest-callback/qready1-bewitched-contribution"
HERB = "oteryn:quest-callback/qready1-threatened-raven-herb"


# BR 437123 supplies the ingredients, their Favor values and the four-day event.
# Oteryn rotates through the twelve ingredients in this fixed order.
INGREDIENTS = [
    (8031, "spider fangs", 5), (5894, "bat wings", 10),
    (10301, "centipede legs", 10), (11472, "minotaur horns", 15),
    (18925, "lancets", 15), (9692, "lumps of dirt", 5),
    (17461, "marsh stalker beaks", 10), (10315, "sulphurous stones", 15),
    (9651, "scorpion tails", 10), (11512, "small flasks of eyedrops", 15),
    (10281, "tarantula eggs", 15), (11539, "goblin ears", 5),
]
FIREWOOD = 11982
QUEST = "oteryn:quest.authored.bewitched"
FAVOUR = "oteryn:quest-progress/bewitched/favour"
CONTRIBUTED = "oteryn:quest-progress/qready1-clock/qready1-bewitched-contribution"
SOURCE = "https://www.tibiawiki.com.br/index.php?curid=3285&oldid=437123"
ACHIEVEMENTS = "https://tibia.fandom.com/wiki/Bewitched/Spoiler#Achievements"
COUNTERS = ("oteryn:quest-progress/bewitched/ingredients", "oteryn:quest-progress/bewitched/wood")
ROUNDS = "content/encounters/world-quests/bewitched-rounds.json"
REWARDS = "content/quests/npc-callbacks/bewitched.json"


def contribution(item, points, selector):
    return {
        "key": f"oteryn:quest-callback/bewitched/offer-{item}",
        "quest": QUEST,
        "trigger": "use",
        "selector": selector,
        "requires_world_admission": True,
        "reversible": False,
        "passages": [],
        "storage": [],
        "offerings": [],
        "state_ops": [{
            "track": FAVOUR,
            "from": {"kind": "any"},
            "effect": {"kind": "add", "value": points},
        }, {
            # The ward admits its Bane Bringer for a day after a contribution.
            "track": CONTRIBUTED,
            "from": {"kind": "any"},
            "effect": {"kind": "set_now"},
        }, {
            "track": COUNTERS[1] if item == FIREWOOD else COUNTERS[0],
            "from": {"kind": "any"},
            "effect": {"kind": "add", "value": 1},
        }],
        "item_on_target": {
            "item": f"oteryn:item.tibia.i{item}",
            "count": 1,
            "selected_instance": True,
        },
        "return_on_failure": False,
        "failure_message": "There is no need for that ingredient right now.",
        "sources": [SOURCE, ACHIEVEMENTS],
    }


def rewards():
    potions = [
        ("mana potion", 268, 5), ("strong mana potion", 237, 8),
        ("great mana potion", 238, 12), ("ultimate mana potion", 23373, 37),
        ("health potion", 266, 5), ("strong health potion", 236, 10),
        ("great health potion", 239, 19), ("ultimate health potion", 7643, 31),
        ("supreme health potion", 23375, 51), ("great spirit potion", 7642, 19),
        ("ultimate spirit potion", 23374, 35),
    ]
    tracks = [{"key": FAVOUR, "quest": QUEST, "initial": 0, "min": 0,
               "max": 2**63 - 1, "writable": True, "sources": [SOURCE]}]
    kits = [("black raven kit", 30371, 1000), ("grey raven kit", 30372, 1000),
            ("white raven kit", 30373, 1000)]
    callbacks = []
    for name, item, price in [*potions, *kits]:
        callbacks.append({
            "key": f"oteryn:quest-reward/bewitched/offer-{item}",
            "quest": QUEST,
            "npc": "oteryn:npc.minzy",
            "keywords": [name],
            "topic": 0,
            "next_topic": 0,
            "storage": [],
            "state_ops": [{
                "track": FAVOUR,
                "from": {"kind": "between", "minimum": price, "maximum": 2**63-1},
                "effect": {"kind": "add", "value": -price},
            }],
            "take": [],
            "give": {"item": f"oteryn:item.tibia.i{item}", "count": 1},
            "per_occurrence_mint": True,
            "reply": [f"Here is your {name}."],
            "failure_reply": [f"You need {price} Favor and space in your backpack."],
            "sources": [SOURCE],
        })
        if (name, item, price) in kits:
            stamp = f"oteryn:quest-progress/bewitched/redeemed-{item}"
            tracks.append({"key": stamp, "quest": QUEST, "initial": 0, "min": 0,
                           "max": 2**63 - 1, "writable": True, "sources": [SOURCE]})
            callbacks[-1]["state_ops"].append({
                "track": stamp,
                "from": {"kind": "any"},
                "effect": {"kind": "set_now"},
            })
            callbacks[-1]["failure_reply"].append("You can claim only one raven kit per year.")
    tracks.extend({"key": key, "quest": QUEST, "initial": 0, "min": 0,
                   "max": 2**63 - 1, "writable": True, "sources": [ACHIEVEMENTS]}
                  for key in COUNTERS)
    return {"schema": 1, "tracks": tracks, "callbacks": callbacks}


def build(root=ROOT):
    definitions = [
        r["definition"]
        for p in (root / "content/quests/definitions").glob("quests-*.json")
        for r in json.loads(p.read_bytes())["records"]
    ]
    recipe = next(
        d["recipe"]
        for d in definitions
        if d["identity"]["key"] == "oteryn:quest.authored.bewitched"
    )
    stages = {s["key"]: s for s in recipe["stages"]}
    if (
        recipe["repeat"]["kind"] != "daily"
        or stages["s2"]["count"] != 3
        or stages["s3"]["count"] != 3
        or stages["s4"]["kind"] != "use"
    ):
        raise ValueError("M19_BEWITCHED_RECIPE_CHANGED")

    def callback(key, quest, position, appearance, seconds, source):
        clock = "oteryn:quest-progress/qready1-clock/" + key.rsplit("/", 1)[1]
        x, y, floor = position
        return {
            "key": key,
            "quest": quest,
            "trigger": "use",
            "selector": {
                "position": {"x": x, "y": y, "floor": floor},
                "appearance": appearance,
                "unique": None,
                "action": None,
            },
            "lever": None,
            "reversible": False,
            "passages": [],
            "teleport": None,
            "storage": [],
            "state_ops": [
                {
                    "track": clock,
                    "from": {"kind": "elapsed_at_least", "seconds": seconds},
                    "effect": {"kind": "set_now"},
                }
            ],
            "offerings": [],
            "item_on_target": None,
            "return_on_failure": False,
            "failure_message": "You cannot do that again yet, or the required items are missing.",
            "sources": [source],
        }

    cauldron = callback(
        BEWITCHED,
        "oteryn:quest.authored.bewitched",
        CAULDRON,
        12023,
        86400,
        "oteryn:authored:bewitched/s4",
    )
    # q115 train 2 (pt-w15d cauldron defence): each daily contribution resets the
    # defence rounds and the Bane Bringer flag.
    resets = {
        "oteryn:quest-progress/authored/bewitched/defense": 3,
        "oteryn:quest-progress/authored/bewitched/bane-bringer": 1,
    }
    ordered = {}
    for name, value in cauldron.items():
        if name == "storage":
            ordered[name] = [
                {"track": track, "minimum": 0, "maximum": maximum, "set": 0}
                for track, maximum in resets.items()
            ]
            ordered["track_initials"] = {track: 0 for track in sorted(resets)}
        else:
            ordered[name] = value
    cauldron = ordered
    cauldron["selector"]["native"] = {
        "position": cauldron["selector"]["position"],
        "ordinal": 1,
        "appearance": 12023,
    }
    cauldron["offerings"] = [
        {
            "position": {"x": 32769, "y": 32025, "floor": -8},
            "item": "oteryn:item.tibia.i8031",
            "count": 3,
        },
        {
            "position": {"x": 32769, "y": 32027, "floor": -8},
            "item": "oteryn:item.tibia.i11982",
            "count": 3,
        },
    ]
    herb = callback(
        HERB,
        "oteryn:quest.threatened_dreams_quest",
        RAVEN,
        25783,
        60 * 30 * 1000,
        "crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/scripts/quests/threatened_dreams_quest/event_raven_herb_bush.lua:36-52",
    )
    herb["effects"] = {
        "item_reward": {"item": "oteryn:item.tibia.i5953", "count": 1, "contents": []},
        "item_reward_cycle": herb["state_ops"][0]["track"],
    }
    captain = callback(
        CAPTAIN,
        "oteryn:quest.captain_iglues_treasure_quest",
        (32038, 32121, -13),
        2472,
        86_400,
        "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/startup/tables/container_books_3.lua:2937-2951",
    )
    captain["sources"].append(
        "tibiawiki:Captain Iglues Treasure Quest/Spoiler:1013321:daily-respawn"
    )
    captain["selector"]["native"] = {
        "position": captain["selector"]["position"],
        "ordinal": 1,
        "appearance": 2472,
    }
    captain["effects"] = {
        "item_reward": {
            "item": "oteryn:item.tibia.i3506",
            "count": 1,
            "text": "Treasure of Captain Iglue",
            "additional": [{"item": "oteryn:item.tibia.i3579", "count": 12}],
        },
        "item_reward_cycle": captain["state_ops"][0]["track"],
    }
    captain["requires_world_admission"] = True
    captain["failure_message"] = "The chest is empty."
    landmark = {
        "schema": "OTERYN_AUTHORED_QUEST_LANDMARK/v1",
        "basis": "CHOSEN_OTERYN_APPROXIMATION",
        "quest": cauldron["quest"],
        "position": list(CAULDRON),
        "source_item_id": 12023,
        "base_ground": 1210,
        "native_ordinal": 1,
        "area": "oteryn:content.area.subregion.green_claw_swamp",
        "note": "Chosen walkable room one floor beneath Green Claw Swamp; source map and Item are retained, placement is Oteryn-authored.",
    }
    light_period_items = [
        {
            "callback": HERB,
            "period": "night",
            "source": "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/threatened_dreams_quest/event_raven_herb_bush.lua:1-28",
        }
    ]
    rounds = {
        "key": "oteryn:world-event.bewitched",
        "start_month": 6,
        "start_day": 21,
        "round_seconds": 8 * 60 * 60,
        "wave_seconds": 10 * 60,
        "goal": 200,
        "subjects": [{"item": f"oteryn:item.tibia.i{item}", "name": name}
                     for item, name, _ in INGREDIENTS],
        "bonus_seconds": 10 * 24 * 60 * 60,
        "experience_percent": 50,
        "raid": {
            "key": "oteryn:raid.bewitched",
            "boss": "oteryn:creature.bane_lord",
            "interval_seconds": 1500,
            "tick_sample": [30, 232],
            "boss_sample": [16, 30],
            "sources": ["https://tibia.fandom.com/wiki/Bewitched/Spoiler",
                        "https://tibia.fandom.com/wiki/Bewitched/Statistics"],
        },
    }
    offers = [contribution(item, points, cauldron["selector"])
              for item, _, points in [*INGREDIENTS, (FIREWOOD, "firewood", 1)]]
    return {
        OUTPUT: {
            "schema": 1,
            "callbacks": [captain, cauldron, herb, *offers],
            "light_period_items": light_period_items,
        },
        LANDMARK: landmark,
        REWARDS: rewards(),
        ROUNDS: rounds,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for path, document in build().items():
        data = (json.dumps(document, indent=2, ensure_ascii=False) + "\n").encode()
        if args.check:
            if (ROOT / path).read_bytes() != data:
                raise SystemExit("M19_CLOCK_BINDING_DRIFT: " + path)
        else:
            (ROOT / path).write_bytes(data)

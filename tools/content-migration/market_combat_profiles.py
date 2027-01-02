"""Complete the Market-only combat facts after the ordinary equipment passes."""

import json

from crystal_equipment_slice_4 import equipment_pattern, global_augments
from import_cyclopedia_global import known, load_capture

PACKET = "tools/content-schema/native-gameplay/market-combat-profiles.json"


def admit(root, records):
    packet = json.loads((root / PACKET).read_bytes())
    facts = packet["records"]
    if packet["schema"] != "OTERYN_MARKET_COMBAT_PROFILES/v1" or [
        fact["item_id"] for fact in facts
    ] != [*range(51270, 51275), 53855]:
        raise ValueError("Market combat packet membership")
    capture = load_capture(root)
    by_key = {row["production_definition"]["production_key"]: row for row in records}
    for fact in facts:
        identifier = fact["item_id"]
        row = by_key[f"oteryn:item.tibia.i{identifier}"]
        basic = capture[identifier]["basic"]
        if identifier == 53855:
            semantics = row["semantics"]
            weapon = semantics["weapon"]["value"]
            if (
                basic["Body Position"] != "weapon hand"
                or basic["Weapon Type"] != "missile"
                or weapon["attack"] != known(int(basic["Attack"]))
                or weapon["defense"] != known(int(basic["Defence"]))
                or weapon["weapon_type"] != {"state": "UNKNOWN"}
                or "equipment" in semantics
            ):
                raise ValueError("Conflicting Market missile profile")
            weapon["weapon_type"] = known(fact["weapon_type"])
            pattern = equipment_pattern({"weapontype": fact["weapon_type"].lower()})
            semantics["equipment"] = known({"patterns": known([pattern])})
        else:
            [augment] = global_augments(basic["Augments"])
            # The selected native spells omit the Global display prefix.
            augment["spell"] = augment["spell"].removeprefix("summon ")
            if augment != fact["augment"] or row["attributes"].get("spell_augments"):
                raise ValueError(f"Conflicting familiar augment: {identifier}")
            row["attributes"]["spell_augments"] = [augment]

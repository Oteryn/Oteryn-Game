"""Register the Forgotten Knowledge plant encounter's jade map object."""

from boss_conditional_item_reference import definition

# Crystal 201189f8 data-global/scripts/quests/forgotten_knowledge/actions_plant.lua
# lines 394, 399-400 and 482 remove and recreate this 15.30 client appearance.
# data/items/items.xml:28020-28021 skips it, so only its identity is known.
KEY = "oteryn:item.tibia.i11108"


def extend_records(records):
    expected = definition(KEY)
    existing = [row for row in records if row["identity"]["key"] == KEY]
    if not existing:
        records.append(expected)
    elif existing != [expected]:
        raise ValueError(f"Forgotten Knowledge reference changed: {KEY}")

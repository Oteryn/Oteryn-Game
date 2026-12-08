"""Align the Asuri investigation with the current Within the Tides source."""

from quest_completion_authoring import validate_journey

QUEST = "oteryn:quest.within_the_tides_quest"
WALKTHROUGH = "https://www.tibiawiki.com.br/wiki/Within_the_Tides_Quest#Of_Feathers_and_Flowers"


def apply(records):
    definition, = (
        row["definition"] for row in records if row["definition"]["identity"]["key"] == QUEST
    )
    recipe = definition["oteryn_recipe"]["payload"]["recipe"]
    investigate = recipe["stages"][0]
    if (investigate["key"], investigate["kind"], investigate["targets"]) != ("s1", "talk", ["Tarun"]):
        raise ValueError("Within the Tides baseline investigation differs")
    investigate["objective"] = (
        "Accept Tarun's investigation, recover the Moonlight Aster's letter from the Ornate Case, "
        "report to Tarun, and ask Gilmak Copperbeard about the Nagas."
    )
    investigate["targets"] = ["Tarun", "Ornate Case", "Gilmak Copperbeard"]
    recipe["source_notes"].append(WALKTHROUGH)
    validate_journey(recipe)

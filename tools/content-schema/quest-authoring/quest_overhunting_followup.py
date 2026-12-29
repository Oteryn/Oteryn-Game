"""Align the chosen daily capture route with Benevola's native mission."""

from quest_completion_authoring import validate_journey

QUEST = "oteryn:quest.overhunting_world_change"
BENEVOLA = "https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/benevola.lua#L129-L162"
WALKTHROUGH = "https://tibia.fandom.com/wiki/Overhunting_World_Change/Spoiler"


def apply(records):
    definition, = (r["definition"] for r in records if r["definition"]["identity"]["key"] == QUEST)
    recipe = definition["oteryn_recipe"]["payload"]["recipe"]
    start, _, capture, report = recipe["stages"]
    if ((start["key"], start["kind"], start["targets"]) != ("s1", "talk", ["Guide NPC"])
            or (capture["key"], capture["kind"], capture["count"]) != ("s3", "use", 5)
            or (report["key"], report["kind"], report["targets"]) != ("s4", "complete", ["Guide NPC"])):
        raise ValueError("Overhunting baseline route differs")

    start["objective"] = (
        "O stan populacji możesz zapytać przewodnika (overhunting). "
        "Przed polowaniem porozmawiaj z Benevolą i powiedz „mission”, aby przyjąć zadanie."
    )
    start["targets"] = ["Benevola"]
    capture["objective"] = "Zwab pięć Starving Wolves na aktywne pułapki i podnieś każdego schwytanego wilka."
    report["objective"] = (
        "Wróć do Benevoli i powiedz „mission”, aby zgłosić wykonanie zadania. "
        "Potwierdź słowem „yes”, aby przekazać jej jednego schwytanego wilka."
    )
    report["targets"] = ["Benevola"]
    recipe["source_notes"].extend([BENEVOLA, WALKTHROUGH])
    validate_journey(recipe)

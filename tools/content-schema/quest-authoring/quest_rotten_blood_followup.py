"""Project the Global route without changing the archived chosen recipe."""
from quest_completion_authoring import validate_journey

QUEST = "oteryn:quest.rotten_blood_quest"
SPOILER = "https://tibia.fandom.com/index.php?curid=102953&oldid=1107075"
BASIS = "CHOSEN_OTERYN_APPROXIMATION"


def apply(records):
    chosen, = (r["definition"]["oteryn_recipe"] for r in records
               if r["definition"]["identity"]["key"] == QUEST)
    payload = chosen["payload"]
    recipe = payload["recipe"]
    children = ["Chagorz", "Ichgahal", "Murcion", "Vemiath"]
    if (chosen["runtime_enabled"] is not False
            or sorted(s["targets"][0] for s in recipe["stages"][1:5]) != children
            or [r["name"] for r in recipe["reward_intents"]] != ["Bag You Covet"]):
        raise ValueError("Rotten Blood baseline recipe differs")

    recipe["stages"] = [
        dict(key="s1", kind="explore", count=1, basis=BASIS, next=["s2"],
             objective="Uzyskaj dostęp do Blood Vestibule.", targets=["Blood Vestibule"]),
        dict(key="s2", kind="kill", count=4, basis=BASIS, next=["s3"],
             objective="Pokonaj każde z czworga dzieci Bakragore w dowolnej kolejności i zbierz cztery skażenia.",
             targets=children),
        dict(key="s3", kind="kill", count=1, basis=BASIS, next=["s4"],
             objective="Pokonaj Bakragore.", targets=["Bakragore"]),
        dict(key="s4", kind="complete", count=1, basis=BASIS, next=[],
             objective="Po pierwszym zwycięstwie otrzymasz podstawowy strój Decaying Defender "
                       "i możliwość składania Crimson Offerings.", targets=["Bakragore"]),
    ]
    payload["title_stage_keys"] = {recipe["wiki_title"]: [s["key"] for s in recipe["stages"]]}
    recipe["reward_intents"] = [
        dict(kind="outfit", name="Decaying Defender", count=1, basis=BASIS),
        dict(kind="access", name="Crimson Offering", count=1, basis=BASIS),
    ]
    recipe["adaptations"] = [
        "Każde z czworga dzieci liczy się tylko raz. Kolejność walk jest dowolna.",
        "Bag You Covet to losowy łup. Szansa rośnie po każdym zwycięstwie bez torby "
        "i wraca do podstawowej wartości po jej zdobyciu.",
    ]
    recipe["source_notes"].append(SPOILER)
    validate_journey(recipe)

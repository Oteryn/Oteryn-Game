"""Describe the Hive's served scent and journal thresholds in the chosen recipe."""

QUEST = "oteryn:quest.authored.hive_born_world_change"
HISTORICAL = "Global thresholds of 200 daily task actions"
SERVED = (
    "Orockle exchanges fifty Favour Points for a scent that lasts seven days. "
    "The eastern rooms require stage two or higher and the western rooms require stage three. "
    "Journal completion records the ten-kill western challenge and does not extend the scent."
)


def apply(records):
    recipe, = (r["definition"]["recipe"] for r in records if r["definition"]["identity"]["key"] == QUEST)
    if not recipe["adaptations"][0].startswith(HISTORICAL):
        raise ValueError("Hive Born baseline recipe differs")
    recipe["adaptations"][0] = SERVED

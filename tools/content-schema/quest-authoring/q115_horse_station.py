"""Materialize Crystal's two station rental dialogues and reciprocal coach routes."""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.horse_station_world_change"
TRACK = "oteryn:quest-progress/horse-station/rental-start"
SOURCE = ("https://raw.githubusercontent.com/zimbadev/crystalserver/"
          "201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/")
ROUTES = ROOT / "crates/gameplay/content/src/content/npc_catalogue/travel_routes.json"


def write(path, data):
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main():
    callbacks, offers, routes = [], [], []
    for station, city, x, y in (
        ("appaloosa", "thais", 32449, 32226),
        ("palomino", "venore", 32850, 32124),
    ):
        npc = f"oteryn:npc.{station}"
        offers.append(dict(
            npc=npc, keywords=["rent", "horses"], topic=0, next_topic=2, storage=[],
            reply=["Would you like to rent a horse for one day for 500 gold?"],
        ))
        offers.append(dict(
            npc=npc, keywords=["no"], topic=2, next_topic=0, storage=[],
            reply=["Then not."],
        ))
        callbacks.append(dict(
            key=f"oteryn:quest-reward/horse-station/{station}/rent",
            quest=QUEST, npc=npc, keywords=["yes"], topic=2, next_topic=0,
            storage=[], take=[], give=None, outfit=None,
            state_ops=[dict(track=TRACK, **{
                "from": {"kind": "elapsed_at_least", "seconds": 86400},
                "effect": {"kind": "set_now"},
            })],
            fee={"gold": 500, "include_bank": True},
            achievement="oteryn:achievement/natural_born_cowboy",
            reply=["Your horse is available for the next 24 hours."],
            failure_reply=["I can't rent you a horse right now."],
            sources=[f"{SOURCE}{station}.lua#L183-L223"],
        ))
        routes.append(dict(
            key=f"oteryn:service.travel.{station}/{city}",
            keyword="transport", aliases=[city], price=125, premium=False,
            x=x, y=y, floor=7, postman=False, held=False, carpet=False,
            native_addition=True, world_change="horse_station/stabled",
        ))
    quests = ROOT / "content/quests"
    write(quests / "npc-callbacks/horse-station.json", dict(
        schema=1, tracks=[dict(key=TRACK, quest=QUEST, initial=0, min=0,
                               max=9223372036854775807, writable=True,
                               sources=[f"{SOURCE}palomino.lua#L207-L220"])],
        callbacks=callbacks,
    ))
    write(quests / "npc-offers/horse-station.json", dict(schema=1, offers=offers))
    text = ROUTES.read_text(encoding="utf-8")
    for route in routes:
        entries = list(re.finditer(r"(?m)^  \{\n.*?^  \},?", text, re.DOTALL))
        successors = (entry for entry in entries
                      if json.loads(entry[0].rstrip(","))["key"] >= route["key"])
        successor = next(successors)
        rendered = "\n".join("  " + line for line in json.dumps(route, indent=2).splitlines())
        if json.loads(successor[0].rstrip(","))["key"] == route["key"]:
            text = text[:successor.start()] + rendered + "," + text[successor.end():]
        else:
            text = text[:successor.start()] + rendered + ",\n" + text[successor.start():]
    ROUTES.write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()

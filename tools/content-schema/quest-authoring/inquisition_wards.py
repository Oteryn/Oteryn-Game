"""Lower Crystal's Inquisition ward exits, shortcuts, and terminal chest choices."""

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = ROOT / "content/quests/world-callbacks/inquisition-wards.json"
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
QUEST = "oteryn:quest.the_inquisition_quest"
TRACK = "oteryn:quest-progress/quest/u8_2/the_inquisition_quest/"
SCRIPTS = "data-global/scripts/quests/the_inquisition_quest"
# UID, destination, return shortcut, and the ward's original spawn anchors.
WARDS = (
    (2151, (33069, 31782, 13), 2153, (("ushuriel", 33166, 31728),)),
    (2157, (33372, 31613, 14), 2159, (("zugurosh", 33139, 31692),)),
    (2162, (33153, 31782, 12), 2164, (("madareth", 33197, 31757),)),
    (2168, (33038, 31753, 15), 2170, (("latrivan", 33228, 31728), ("golgordan", 33236, 31728))),
    (2174, (33199, 31686, 12), 2176, (("annihilon", 33197, 31690),)),
    (2178, (33110, 31682, 12), None, (("hellgorak", 33104, 31722),)),
)
REWARDS = (8062, 8090, 8053, 8060, 8023, 8096, 8100, 8102, 8026, 50261)


def position(x, y, z):
    return dict(x=x, y=y, floor=-z)


def cite(file, lines):
    return f"crystal:{REVISION}:{SCRIPTS}/{file}:{lines}"


def storage(track, minimum, maximum, value, **options):
    return dict(track=TRACK + track, minimum=minimum, maximum=maximum, set=value, **options)


def base(uid, label, trigger, source):
    suffix = label if uid is None else f"{label}-{uid}"
    return dict(
        key=f"oteryn:quest-callback/inquisition-{suffix}", quest=QUEST, trigger=trigger,
        selector=dict(position=None, unique=uid, action=None, appearance=None),
        lever=None, reversible=False, passages=[], teleport=None, storage=[], offerings=[],
        return_on_failure=False, failure_message=None, sources=[source],
    )


def callbacks():
    movement = cite("movements_teleport_main.lua", "1-219")
    entry = base(2150, "portal", "step_in", movement)
    entry["teleport"] = position(33158, 31728, 11)
    yield entry
    for rank, (exit_uid, destination, shortcut_uid, members) in enumerate(WARDS, 1):
        exit_callback = base(exit_uid, "portal", "step_in", movement)
        exit_callback.update(
            teleport=position(*destination),
            failure_teleport=position(33165, 31709, 14),
            return_on_failure=True,
            requires_world_admission=True,
            storage=[storage("enter_teleport", 0, 2147483647, rank, at_least=True)],
            effects=dict(combat_gate=dict(
                window_ms=600_000,
                members=[dict(creature=f"oteryn:creature.{name}", spawn=position(x, y, 11))
                         for name, x, y in members],
            )),
        )
        exit_callback["sources"].append(cite("creaturescripts_inquisition_boss.lua", "1-32"))
        yield exit_callback
        if shortcut_uid is not None:
            shortcut = base(shortcut_uid, "portal", "step_in", movement)
            shortcut.update(
                teleport=position(*destination),
                return_on_failure=True,
                storage=[storage("enter_teleport", rank, 2147483647, rank, read_only=True)],
            )
            yield shortcut

    # All three entrance tiles share one per-character warning.
    warning = base(None, "room-warning", "step_in", cite("movements_reward_room_text.lua", "1-23"))
    warning["selector"].update(
        position=position(32318, 32251, 9),
        position_aliases=[position(32319, 32251, 9), position(32320, 32251, 9)],
    )
    warning.update(
        storage=[storage("reward_room_text", 0, 1, 2)],
        requires_world_admission=True,
        effects=dict(player_speech="You can choose exactly one of these chests. Choose wisely!"),
    )
    yield warning

    for uid, item in enumerate(REWARDS, 1300):
        reward = base(uid, "reward", "use", cite("actions_rewards.lua", "1-34"))
        reward.update(
            requires_world_admission=True,
            completes=True,
            storage=[
                storage("reward", 0, 0, 1),
                storage("questline", 24, 24, 25),
                storage("mission07", 4, 4, 5),
            ],
            item_reward=dict(item=f"oteryn:item.tibia.i{item}", count=1),
            reward_bundle=True,
            effects=dict(outfit_reward=dict(outfit="oteryn:outfit.demon_hunter", addons=3)),
            achievements=["oteryn:achievement/master_of_the_nexus"],
        )
        reward["sources"].append(f"crystal:{REVISION}:data-global/npc/henricus.lua:305-311")
        yield reward


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    text = json.dumps(dict(schema=1, callbacks=sorted(callbacks(), key=lambda row: row["key"])), indent=2) + "\n"
    if args.check:
        if OUTPUT.read_text() != text:
            raise SystemExit(f"stale generated callbacks: {OUTPUT}")
    else:
        OUTPUT.write_text(text)


if __name__ == "__main__":
    main()

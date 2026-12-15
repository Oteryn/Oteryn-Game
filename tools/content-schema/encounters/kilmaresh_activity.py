"""Lower Crystal 201189f's Urmahlullu health callback and five monster profiles."""
import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
BASE = Path("content/encounters/bosses")
TARGET = BASE / "kilmaresh-urmahlullu.json"
LEVER = "data-global/scripts/actions/bosses_levers/urmahlullu_the_immaculate.lua"
CALLBACK = "data-global/scripts/creaturescripts/monster/urmahlullu_change.lua"
# Maximum HP comes from each source monster. The next form's starting HP is
# the absolute threshold on the outgoing form (callback lines 11–17, 76–87).
FORMS = (
    ("urmahlullu_the_immaculate", 512000, "fd18b84ac984b99522188bf5be22068b43fe42867c8056f6c5dc11a1deabcd1f"),
    ("wildness_of_urmahlullu", 400000, "ab55d00afd8e1df050bacca4c6a160778670aa209081ddbcbb7016eba8bd8ad7"),
    ("urmahlullu_the_tamed", 300000, "baac1e4b7ba47d8ea469e65bfd0b8e188008f602760bdddf9f40071beaafa2f3"),
    ("wisdom_of_urmahlullu", 200000, "a0f5240eff861cf16c0cb9dc1e6efffd2a5756032ca39d5aa8dbd48e108d83d8"),
    ("urmahlullu_the_weakened", 100000, "40b14adc550b619fd7c55966c387da555d402d0dd45134daf9e8152a68e58c99"),
)


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()


def build():
    levers = json.loads((ROOT / BASE / "crystal-lever-candidates.json").read_bytes())
    candidate = next(row for row in levers["records"] if row["path"] == LEVER).copy()
    source_lever_digest = candidate.pop("sha256")
    candidate.update(required_callbacks=["BossLeverOnDeath", "UrmahlulluChanges"], callbacks_known=True)
    forms = [
        {
            "creature": f"oteryn:creature.{name}",
            "maximum_health": health,
            "advance_at_health": FORMS[index + 1][1] if index + 1 < len(FORMS) else None,
        }
        for index, (name, health, _) in enumerate(FORMS)
    ]
    document = {
        "source_revision": levers["source_revision"],
        "sources": {
            LEVER: source_lever_digest,
            CALLBACK: "80c3c1b7752e2c40397510f030da6d87d9db10f8d6a2c9c887c14fcc9100336b",
            **{
                f"data-global/monster/quests/kilmaresh/{name}.lua": digest
                for name, _, digest in FORMS
            },
        },
        "candidate": candidate,
        "sequence": {"forms": forms, "advance_delay_ms": 50, "revert_delay_ms": 60000},
    }
    candidate["sha256"] = hashlib.sha256(canonical(document)).hexdigest()
    return canonical(document) + b"\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    # regenerate_content.py passes the content root to every authoring tool.
    parser.add_argument("content", nargs="?")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = build()
    if args.check:
        if (ROOT / TARGET).read_bytes() != output:
            raise ValueError("stale Kilmaresh activity")
    else:
        (ROOT / TARGET).write_bytes(output)


if __name__ == "__main__":
    main()

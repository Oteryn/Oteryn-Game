"""Generate the Global source records for the Summer player's boss-entry routes."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = ROOT / "content/encounters/bosses/summer-entry-evidence.json"
MAKE_BELIEVE = "https://www.tibiawiki.com.br/wiki/Make_Believe_Quest"
SHARDS = "https://www.tibiawiki.com.br/wiki/Shards_of_a_Broken_Moon_Quest"
MAKE_BELIEVE_EN = "https://tibia.fandom.com/wiki/Make_Believe_Quest/Spoiler"

# Coordinates are labelled by what the walkthrough actually locates. In particular,
# a room marker does not identify a lever or the ordered participant tiles.
ENTRIES = (
    {
        "boss": "Maior Domus",
        "prerequisite": "Defeat Mimar Haffar and speak to Doctor Marrow about the traitor.",
        "trigger": "party_lever",
        "anchors": [
            {"kind": "fortress_top_floor", "cell": [33991, 32622, 1], "source": MAKE_BELIEVE},
            {"kind": "lever_room", "cell": [33974, 32637, 1], "source": MAKE_BELIEVE_EN},
        ],
        "sources": [MAKE_BELIEVE + "#Boss:_Maior_Domus", MAKE_BELIEVE_EN + "#Maior_Domus"],
    },
    {
        "boss": "Mimar Haffar",
        "prerequisite": "Complete the cult excavation's gong and colour sequence.",
        "trigger": "party_lever",
        "anchors": [
            {"kind": "crater_approach_portal", "cell": [34138, 32633, 7], "source": MAKE_BELIEVE},
            {"kind": "boss_room", "cell": [34144, 32672, 6], "source": MAKE_BELIEVE},
        ],
        "sources": [MAKE_BELIEVE + "#Boss:_Mimar_Haffar", MAKE_BELIEVE_EN + "#Mimar_Haffar"],
    },
    {
        "boss": "Phosphorus",
        "prerequisite": "Defeat Maior Domus and complete the Petrified Fanatic floor puzzle.",
        "trigger": "party_lever",
        "anchors": [
            {"kind": "fanatic_approach", "cell": [33989, 32623, 1], "source": MAKE_BELIEVE_EN},
        ],
        "sources": [MAKE_BELIEVE + "#Boss:_Phosphorus", MAKE_BELIEVE_EN + "#Final_Battle"],
    },
    {
        "boss": "Rakesh Moonfang",
        "prerequisite": "Accept Niral's request in the Moon Wing beneath Oskayaat.",
        "trigger": "portal",
        "anchors": [
            {"kind": "encounter_reference", "cell": [33039, 32964, 8], "source": SHARDS},
        ],
        "sources": [SHARDS + "#Defeat_Rakesh_Moonfang"],
    },
    {
        "boss": "The Moonsnow Magnolia",
        "prerequisite": "Reveal all four fallen-star glyphs by applying blessed blue lava.",
        "trigger": "portal",
        "anchors": [
            {"kind": "entrance_portal", "cell": [33901, 32718, 9], "source": SHARDS},
        ],
        "sources": [SHARDS + "#Boss:_The_Moonsnow_Magnolia"],
    },
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    document = {
        "schema": "OTERYN_SUMMER_BOSS_ENTRY_EVIDENCE/v1",
        "runtime_qualified": False,
        "records": ENTRIES,
    }
    expected = json.dumps(document, indent=2, ensure_ascii=False, sort_keys=True) + "\n"
    if args.check:
        if OUTPUT.read_text() != expected:
            parser.exit(1, f"{OUTPUT.relative_to(ROOT)} is out of date\n")
    else:
        OUTPUT.write_text(expected)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Generate the native plain-USE bindings from the pinned donor action table."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = ROOT / "content/quests/fathers-burden-corpse-rewards.json"

# data-global/scripts/quests/fathers_burden/actions_corpse.lua, Crystal
# 201189f871d23597b82caf88fd611454a2ddefb8 and Canary 47dfd51f45280a59a1d3e50ba7edd573d7234446.
CORPSES = (
    (11589, "glitterscale", "scale", 11550, "a flexible dragon scale from Glitterscale"),
    (11590, "heoni", "sinew", 11548, "a strong sinew from Heoni"),
)


def main():
    bindings = {
        f"oteryn:item.tibia.i{corpse}": {
            "creature": f"oteryn:creature.{creature}",
            "claim": f"oteryn:reward-claim.fathers-burden-{claim}",
            "item": f"oteryn:item.tibia.i{reward}",
            "message": f"You recovered {text}.",
        }
        for corpse, creature, claim, reward, text in CORPSES
    }
    OUTPUT.write_text(json.dumps(bindings, indent=2) + "\n")


if __name__ == "__main__":
    main()

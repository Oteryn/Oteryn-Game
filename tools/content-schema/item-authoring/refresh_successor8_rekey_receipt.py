"""Reissue the successor8 receipt pins after the q115 train 2 wiki re-key."""

import json
from pathlib import Path

import lower_wiki_stack_default_successor8_packet as successor
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import rebuild_promotion

BASE = "0f09df5a22a963bbec0abba28b2308c94729aac2"
PREDECESSOR = "docs/agents/evidence/OTV2-20261003-item-stack-default-successor8-current-parent-receipt-v28.json"
PREDECESSOR_SHA = "0aea45e5d8b71fa3c977cccc67c0259d730eec8dad931a3bcb0ab606176cab9d"


def main():
    root = successor.ROOT
    raw = successor.base.checked(root, PREDECESSOR, PREDECESSOR_SHA)
    packet = json.loads(raw)
    # Every changed pin must replay to its frozen bytes (source_relocations).
    receipts.refresh_list(root, packet["source_dependency_pins"])
    receipts.write_successor(
        root,
        (successor.__name__, "RECEIPT", PREDECESSOR, PREDECESSOR_SHA, 29),
        packet,
        raw,
        BASE,
        "q115 train 2 re-keyed four wiki records and qualified two quest Terrain grounds",
        receipts.HERE + Path(__file__).name,
        regenerate_owned_successor=True,
    )
    rebuild_promotion()


if __name__ == "__main__":
    main()

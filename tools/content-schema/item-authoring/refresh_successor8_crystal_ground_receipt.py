"""Reissue the successor8 receipt pins over the qualified Crystal placed ground."""

import json
from pathlib import Path

import lower_wiki_stack_default_successor8_packet as successor
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import rebuild_promotion

BASE = "16ef2789457bd13ac43ae8115940fc41268dafce"
PREDECESSOR = "docs/agents/evidence/OTV2-20261003-item-stack-default-successor8-current-parent-receipt-v29.json"
PREDECESSOR_SHA = "079edda35af5dc2b76580331abde34f9fdb1a5f79e6a8c244829c584b0074848"


def main():
    root = successor.ROOT
    raw = successor.base.checked(root, PREDECESSOR, PREDECESSOR_SHA)
    packet = json.loads(raw)
    # Every changed pin must replay to its frozen bytes (source_relocations).
    receipts.refresh_list(root, packet["source_dependency_pins"])
    receipts.write_successor(
        root,
        (successor.__name__, "RECEIPT", PREDECESSOR, PREDECESSOR_SHA, 30),
        packet,
        raw,
        BASE,
        "S2 port D admitted the Crystal placed ground (terrain-09000-09471)",
        receipts.HERE + Path(__file__).name,
        regenerate_owned_successor=True,
    )
    rebuild_promotion()


if __name__ == "__main__":
    main()

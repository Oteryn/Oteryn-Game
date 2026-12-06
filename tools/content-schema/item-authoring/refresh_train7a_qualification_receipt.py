"""Combine main's successor8 owner inputs with the train's modifier qualification."""

import json
from pathlib import Path

import refresh_classification_modifier_packets as modifiers
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import MODULE, rebuild_promotion

MAIN = "7ffe0ba5a9a5f65d027e48f50e85a31b57df9e06"
TRAIN = "70fbeec1a9d3858b20ad6ba017fcff8cd595eedc"
SOURCE = (
    modifiers.EVIDENCE
    + "20261003-item-stack-default-successor8-current-parent-receipt-v22.json"
)
GROUND = "tools/content-schema/world-authoring/scoped_spawn_ground.py"


def main():
    raw = modifiers.predecessor(SOURCE, MAIN)
    if (receipts.ROOT / SOURCE).read_bytes() != raw:
        raise ValueError("main successor8 predecessor changed")
    packet = json.loads(raw)
    pins = {row["path"]: row for row in packet["source_dependency_pins"]}

    def advance(path, current):
        pin = pins[path]
        if receipts.digest(modifiers.predecessor(path, MAIN)) != pin["sha256"]:
            raise ValueError(f"unexpected successor8 predecessor: {path}")
        pin.update(sha256=receipts.digest(current), bytes=len(current))

    ground = (receipts.ROOT / GROUND).read_bytes()
    if ground != modifiers.predecessor(GROUND, TRAIN):
        raise ValueError("unexpected Sleeping Dragon ground producer")
    advance(GROUND, ground)
    for module, name in (
        (modifiers.elemental, "elemental_magic_modifier"),
        (modifiers.mantra, "mantra_bond_modifier"),
    ):
        modifiers.rebuild(module)
        modifiers.update_consumer(module, name, MAIN)
        advance(
            module.OUTPUT.relative_to(receipts.ROOT).as_posix(),
            module.OUTPUT.read_bytes(),
        )

    receipts.write_successor(
        receipts.ROOT,
        (MODULE, "RECEIPT", SOURCE, receipts.digest(raw), 24),
        packet,
        raw,
        MAIN,
        "Retain main world inputs and replay train 7a modifier and ground evidence",
        receipts.HERE + Path(__file__).name,
    )
    rebuild_promotion()


if __name__ == "__main__":
    main()

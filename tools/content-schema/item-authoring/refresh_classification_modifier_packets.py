"""Rebuild the modifier evidence chain after classification capabilities became optional."""

import json
import subprocess
import sys
from pathlib import Path

import lower_elemental_magic_modifier_packet as elemental
import lower_mantra_bond_modifier_packet as mantra
import lower_numeric_modifier17_packet as numeric
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import rebuild_promotion
from source_relocations import RELOCATIONS

BASE = "43a766d7af43fa55bad2d8d5bd1e8c3853fb294b"
ROOT = receipts.ROOT
EVIDENCE = "docs/agents/evidence/OTV2-"
REASON = "Optional classification capabilities changed modifier source provenance"


def predecessor(path, revision=BASE):
    return subprocess.check_output(["git", "show", f"{revision}:{path}"], cwd=ROOT)


def issue(module, kind, source, version, packet):
    raw = predecessor(source)
    receipts.write_successor(
        ROOT,
        (module, kind, source, receipts.digest(raw), version),
        packet,
        raw,
        BASE,
        REASON,
        receipts.HERE + Path(__file__).name,
    )


def rebuild(module):
    subprocess.run([sys.executable, module.__file__], cwd=ROOT, check=True)
    path = module.OUTPUT.relative_to(ROOT)
    before = json.loads(predecessor(path))
    after = json.loads(module.OUTPUT.read_bytes())
    del before["sources"], after["sources"]
    if before != after:
        raise ValueError(f"modifier qualification decisions changed: {path}")


def update_consumer(module, name, revision=BASE):
    path = (
        ROOT / f"crates/gameplay/content-promotion/src/content/item_{name}_promotion.rs"
    )
    old = receipts.digest(predecessor(module.OUTPUT.relative_to(ROOT), revision))
    new = receipts.digest(module.OUTPUT.read_bytes())
    source = path.read_text()
    if source.count(old) + source.count(new) != 1:
        raise ValueError(f"expected one modifier packet digest: {path}")
    path.write_text(source.replace(old, new))


def main():
    source = EVIDENCE + "20261002-item-mantra-bond-source-qualification-v10.json"
    proof = json.loads(predecessor(source))
    pin = next(pin for pin in proof["input_pins"] if pin["path"] == elemental.ENUM)
    current = (ROOT / elemental.ENUM).read_bytes()
    field = b"    pub capabilities: ReferenceItemField<[ReferenceItemField<bool>; 24]>"
    annotated = b"    #[serde(default)]\n" + field
    if (
        current.count(annotated) != 1
        or receipts.digest(current.replace(annotated, field)) != pin["sha256"]
    ):
        raise ValueError("expected only the classification capabilities default")
    pin.update(sha256=receipts.digest(current), bytes=len(current))
    issue(mantra.__name__, "PROOF", source, 11, proof)
    for module, name in (
        (elemental, "elemental_magic_modifier"),
        (mantra, "mantra_bond_modifier"),
    ):
        rebuild(module)
        update_consumer(module, name)

    source = EVIDENCE + "20261002-item-numeric-modifier17-current-receipt-v12.json"
    receipt = json.loads(predecessor(source))
    compiler = mantra.COMPILER
    if RELOCATIONS.get((compiler, receipt["input_pins"][compiler])) != (
        compiler,
        receipts.digest(predecessor(compiler)),
    ):
        raise ValueError("unexpected numeric17 compiler predecessor")
    receipt["input_pins"][compiler] = receipts.digest((ROOT / compiler).read_bytes())
    issue(numeric.__name__, "RECEIPT", source, 13, receipt)
    rebuild(numeric)

    source = (
        EVIDENCE
        + "20261003-item-stack-default-successor8-current-parent-receipt-v22.json"
    )
    receipt = json.loads(predecessor(source))
    for module in (elemental, mantra):
        path = module.OUTPUT.relative_to(ROOT).as_posix()
        pin = next(
            pin for pin in receipt["source_dependency_pins"] if pin["path"] == path
        )
        if pin["sha256"] != receipts.digest(predecessor(path)):
            raise ValueError(f"unexpected successor8 predecessor: {path}")
        raw = module.OUTPUT.read_bytes()
        pin.update(sha256=receipts.digest(raw), bytes=len(raw))
    issue("lower_wiki_stack_default_successor8_packet", "RECEIPT", source, 23, receipt)
    rebuild_promotion()


if __name__ == "__main__":
    main()

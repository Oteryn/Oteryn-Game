"""Install the original Drift Watch contact into a staged WorldProject."""

import json
from pathlib import Path


PACKET = Path("tools/content-schema/npc-authoring/world-contacts/neris_vale.json")
SCHEMA = "OTERYN_DRIFT_WATCH_WORLD_CONTACT/v1"
OWNER = "neris_vale"
REVISION = "definition-r1"


def _reference(family, key):
    return {"family": family, "key": f"oteryn:{key}.{OWNER}", "revision": REVISION}


def _validate(packet):
    if (
        not isinstance(packet, dict)
        or set(packet) != {"schema", "declarations", "profiles", "references"}
        or packet["schema"] != SCHEMA
    ):
        raise ValueError(f"{PACKET}: invalid Drift Watch source schema")
    if any(
        not isinstance(packet[field], list) or len(packet[field]) != 2
        for field in ("declarations", "profiles", "references")
    ):
        raise ValueError(f"{PACKET}: invalid Drift Watch source population")
    npc, dialogue = packet["declarations"]
    presentation = _reference("Presentation", "presentation.npc")
    behavior = _reference("Behavior", "behavior.npc")
    dialogue_reference = _reference("Dialogue", "dialogue.npc")
    identities = [
        {"key": key, "revision": REVISION}
        for key in (f"oteryn:npc.{OWNER}", dialogue_reference["key"])
    ]
    if (
        [npc["kind"], dialogue["kind"]] != ["NPC", "Dialogue"]
        or [npc["identity"], dialogue["identity"]] != identities
        or npc["presentation"] != presentation
        or npc["behavior"] != behavior
        or npc["dialogue"] != dialogue_reference
        or npc["services"]
        or packet["references"] != [
            {"kind": "Generic", "identity": behavior, "client_projection": "ServerOnly"},
            {"kind": "Generic", "identity": presentation, "client_projection": "ClientSafe"},
        ]
        or {row["target"]["key"]: row["target"] for row in packet["profiles"]}
        != {row["key"]: row for row in (presentation, behavior)}
        or any(row["target"]["family"] != row["data"]["kind"] for row in packet["profiles"])
    ):
        raise ValueError(f"{PACKET}: invalid Drift Watch source ownership")


def _insert(rows, incoming, field):
    key = incoming[field]["key"]
    matches = [row for row in rows if row[field]["key"] == key]
    if matches:
        if matches != [incoming]:
            raise ValueError(f"{key}: authored contact conflicts with existing World records")
        return False

    def family(row):
        return row[field].get("family") or row["kind"]

    incoming_family = family(incoming)
    position = len(rows)
    for i, row in enumerate(rows):
        if family(row) == incoming_family:
            if row[field]["key"] > key:
                position = i
                break
            position = i + 1
    rows.insert(position, incoming)
    return True


def install(root, package):
    """Complete the contact without replacing any pre-existing owner."""
    source = root / PACKET
    if not source.is_file():
        return False
    packet = json.loads(source.read_bytes())
    _validate(packet)
    declarations_path = package / "definitions/declarations.json"
    reference_path = package / "definitions/reference.json"
    declarations = json.loads(declarations_path.read_bytes())
    reference = json.loads(reference_path.read_bytes())
    changed = False
    for records, entries, field in (
        (declarations["records"], packet["declarations"], "identity"),
        (declarations["authoring_profiles"], packet["profiles"], "target"),
        (reference["records"], packet["references"], "identity"),
    ):
        for entry in entries:
            changed |= _insert(records, entry, field)
    if changed:
        for path, document in ((declarations_path, declarations), (reference_path, reference)):
            encoded = json.dumps(document, ensure_ascii=False, separators=(",", ":")) + "\n"
            if path.read_text(encoding="utf-8") != encoded:
                path.write_text(encoded, encoding="utf-8")
    return changed

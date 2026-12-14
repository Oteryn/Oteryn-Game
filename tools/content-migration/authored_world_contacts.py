"""Install original Oteryn contacts into the caller's staged WorldProject."""

import json
import re
from pathlib import Path

PACKET_DIRECTORY = Path("tools/content-schema/npc-authoring/world-contacts")
CONTACTS = ("arden_cole", "mira_sedge", "zella_fenwick")


def rows(path):
    source = json.loads(path.read_bytes())
    slug = path.stem
    slots = ("Head", "Body", "Legs", "Feet")
    if (
        not re.fullmatch(r"[a-z][a-z0-9_]*", slug)
        or set(source) - {"travel"}
        != {"name", "greet", "farewell", "walkaway", "outfit", "palette"}
        or not isinstance(source["name"], str)
        or not source["name"].strip()
        or type(source["outfit"]) is not int
        or not 1 <= source["outfit"] <= 65535
        or set(source["palette"]) != set(slots)
        or any(
            type(v) is not int or not 0 <= v <= 255 for v in source["palette"].values()
        )
        or any(
            not isinstance(source[k], list)
            or not all(isinstance(s, str) and s.strip() for s in source[k])
            for k in ("greet", "farewell", "walkaway")
        )
    ):
        raise ValueError(f"{path}: invalid authored contact")

    def identity(key):
        return {"key": f"oteryn:{key}.{slug}", "revision": "definition-r1"}

    presentation = {"family": "Presentation", **identity("presentation.npc")}
    dialogue = identity("dialogue.npc")
    npc = {
        "kind": "NPC",
        "identity": identity("npc"),
        "presentation": presentation,
        "behavior": None,
        "dialogue": {"family": "Dialogue", **dialogue},
        "services": [],
        "fields": [
            {
                "field_path": "oteryn:source.npc.display_name",
                "value": {"type": "Text", "value": source["name"]},
            }
        ],
    }
    # Match native Dialogue serialization: empty message lists and absent
    # optional fields such as keywords are omitted from canonical rows.
    speech = {
        "kind": "Dialogue",
        "identity": dialogue,
        **{k: source[k] for k in ("greet", "farewell", "walkaway") if source[k]},
        "fields": [],
    }
    profile = {
        "target": presentation,
        "data": {
            "kind": "Presentation",
            "profile": {
                "asset_binding": f"canary.appearance:outfit/{source['outfit']}",
                "palette_bindings": [
                    {
                        "slot": slot,
                        "asset_binding": f"canary.appearance:palette/{source['palette'][slot]}",
                    }
                    for slot in slots
                ],
                "light_level": 0,
            },
        },
    }
    reference = {
        "kind": "Generic",
        "identity": presentation,
        "client_projection": "ClientSafe",
    }
    declarations = [npc, speech]
    if "travel" in source:
        service = identity("service.travel")
        npc["services"].append({"family": "Service", **service})
        # The native Service reader validates the route and owns its gates.
        declarations.append(
            {
                "kind": "Service",
                "identity": service,
                "routes": [source["travel"]],
                "fields": [],
            }
        )
    return declarations, profile, reference


def insert(records, row, identity):
    key = row[identity]["key"]
    matches = [r for r in records if r[identity]["key"] == key]
    if matches:
        if matches != [row]:
            raise ValueError(
                f"{key}: authored contact conflicts with existing World records"
            )
        return False
    records.append(row)
    return True


def install(root, package):
    paths = (root / PACKET_DIRECTORY / f"{contact}.json" for contact in CONTACTS)
    packets = [path for path in paths if path.is_file()]
    if not packets:
        return
    definitions = package / "definitions"
    declarations_path = definitions / "declarations.json"
    reference_path = definitions / "reference.json"
    declarations = json.loads(declarations_path.read_bytes())
    reference = json.loads(reference_path.read_bytes())
    changed = False
    for packet in packets:
        contacts, profile, item = rows(packet)
        for row in contacts:
            changed |= insert(declarations["records"], row, "identity")
        changed |= insert(declarations["authoring_profiles"], profile, "target")
        changed |= insert(reference["records"], item, "identity")
    if changed:
        # The production native writer orders records by family/key after capture.
        for path, document in [
            (declarations_path, declarations),
            (reference_path, reference),
        ]:
            path.write_text(
                json.dumps(document, ensure_ascii=False, separators=(",", ":")) + "\n",
                encoding="utf-8",
            )

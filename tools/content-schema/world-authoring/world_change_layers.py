"""Merge owned World-change rows and serialize the shared runtime document."""

import json


def merge_rows(document, field, rows, key="key", *, owns=None):
    existing = document.get(field, [])
    keys = [row[key] for row in existing]
    if len(keys) != len(set(keys)):
        raise ValueError(f"duplicate keys in World-change {field}")
    replacements = {}
    for row in rows:
        identity = row[key]
        if identity in replacements:
            raise ValueError(
                f"duplicate generated key in World-change {field}: {identity}"
            )
        replacements[identity] = row
    document[field] = [
        row
        for row in existing
        if row[key] not in replacements and (owns is None or not owns(row[key]))
    ] + list(replacements.values())
    return document


def render_layers(document):
    layers = {row["key"]: row for row in document["layers"]}
    if len(layers) != len(document["layers"]):
        raise ValueError("duplicate layer keys in World-change document")
    encounters = document.get("encounters", [])
    encounter_keys = [
        row[field] for row in encounters for field in ("open_layer", "sealed_layer")
    ]
    if len(encounter_keys) != len(set(encounter_keys)):
        raise ValueError("duplicate encounter layer keys in World-change document")

    lines = [
        "{",
        '  "schema": ' + json.dumps(document["schema"]) + ",",
        '  "source_revision": ' + json.dumps(document["source_revision"]) + ",",
    ]
    if "spawn_gates" in document:
        lines.append(
            '  "spawn_gates": '
            + json.dumps(document["spawn_gates"], separators=(",", ":"))
            + ","
        )
    lines.append('  "layers": [')
    for key in sorted(layers.keys() - set(encounter_keys)):
        layer = layers[key]
        header = ", ".join(
            f"{json.dumps(name)}: {json.dumps(value)}"
            for name, value in layer.items()
            if name != "tiles"
        )
        lines.append("    {" + header + ', "tiles": [')
        lines.extend(
            "      "
            + json.dumps(tile, separators=(",", ":"))
            + ("," if index + 1 < len(layer["tiles"]) else "")
            for index, tile in enumerate(layer["tiles"])
        )
        lines.append("    ]},")
    lines.extend(
        "    " + json.dumps(layers[key], separators=(",", ":")) + ","
        for key in encounter_keys
    )
    if layers:
        lines[-1] = lines[-1].removesuffix(",")
    lines.append("  ]")
    for name, value in document.items():
        if name not in {"schema", "source_revision", "spawn_gates", "layers"}:
            lines[-1] += ","
            lines.append("  " + json.dumps(name) + ": " + json.dumps(value, indent=2))
    return "\n".join([*lines, "}", ""])

"""Reconcile Cistern transition records through the canonical World metadata owner."""

import json

import convert_world_metadata as metadata
from crystal_traversal import transition_capture

FAMILY = "Transition.Teleport"


def overlay_outputs(root, records, outputs=None):
    """Keep the other World transition owners and admit each Cistern source exactly."""
    outputs = {} if outputs is None else outputs

    def read(path):
        return outputs[path] if path in outputs else (root / path).read_bytes()

    index_path = f"{metadata.FAMILIES[FAMILY]['dir']}/index.json"
    capture_path = metadata.SUMMARY.relative_to(metadata.ROOT).as_posix()
    index, capture = (json.loads(read(path)) for path in (index_path, capture_path))
    existing = metadata.unique(
        [
            record
            for path in index["shards"]
            for record in json.loads(read(path))["records"]
        ],
        FAMILY,
    )
    if index["record_count"] != len(existing) or index["source"] != capture["source"]:
        raise ValueError("Transition owner inputs disagree")
    by_key = {record["declaration"]["identity"]["key"]: record for record in existing}
    anchors = [
        record["declaration"][field] for record in records for field in ("from", "to")
    ]
    approved = {record["declaration"]["identity"]["key"]: record for record in records}
    source = "oteryn:source.siltglass_cistern"
    for key, record in by_key.items():
        if (
            key in approved
            or record["declaration"]["from"] in anchors
            or any(
                binding["source_key"] == source for binding in record["source_bindings"]
            )
        ) and approved.get(key) != record:
            raise ValueError(f"Conflicting Cistern Transition record: {key}")
    by_key.update(approved)
    merged = metadata.unique(list(by_key.values()), FAMILY)
    transition_capture(capture, merged)
    generated = metadata.shard_files(
        FAMILY, merged, index["source"], index["generator"]
    )
    generated[capture_path] = metadata.canonical(capture)
    return generated

"""Refresh canonical definition digests and verified wiki re-keys after unchanged named Item bindings.

The original evidence bytes and pin are Git-bound. The existing source builder
must reproduce the current evidence. Identities, names, client/wiki evidence,
counts and rules remain exact; no general evidence-pin bypass is provided.
"""

import argparse
import ast
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

import binding_evidence
import eligibility_evidence
import missing_item_proposals

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-migration"))
from source_relocations import WIKI_REKEYS, historical_wiki_snapshot

AUTHOR = "tools/content-schema/imbuement-authoring/imbuement_authoring.py"
BINDINGS = "tools/content-schema/imbuement-authoring/samples/imbuement-bindings.json"
ELIGIBILITY = (
    "tools/content-schema/imbuement-authoring/samples/imbuement-eligibility.json"
)


def verify_reference_only(previous, current, path=()):
    if isinstance(previous, dict) and isinstance(current, dict):
        if previous.keys() != current.keys():
            raise ValueError("BINDING_EVIDENCE_STRUCTURE")
        for key in previous:
            verify_reference_only(previous[key], current[key], path + (key,))
    elif isinstance(previous, list) and isinstance(current, list):
        if len(previous) != len(current):
            raise ValueError("BINDING_EVIDENCE_STRUCTURE")
        for index, (before, after) in enumerate(zip(previous, current)):
            verify_reference_only(before, after, path + (index,))
    elif path[-2:] in (
        ("canonical", "definition_sha256"),
        ("identity_evidence", "canonical_definition_sha256"),
    ):
        if (
            not isinstance(current, str)
            or len(current) != 64
            or any(c not in "0123456789abcdef" for c in current)
        ):
            raise ValueError("BINDING_EVIDENCE_DEFINITION_DIGEST")
    elif previous != current:
        raise ValueError("BINDING_EVIDENCE_NONREFERENCE_CHANGE: " + str(path))


def accept_named_items(previous, fresh):
    """An Item that only the revisioned wiki proved may gain its canonical name.

    The canonical name must equal the client name; every other field, the bound
    Item included, still has to match in verify_reference_only."""
    for before, after in zip(previous["items"], fresh["items"], strict=True):
        name = after["identity_evidence"].get("canonical_name")
        if (
            before["binding_status"] == "CLIENT_AND_REVISIONED_WIKI_CANONICAL_EXISTS"
            and before["identity_evidence"].get("canonical_name") is None
            and after["binding_status"] == "CLIENT_AND_CANONICAL_NAME"
            and isinstance(name, str)
            and name.casefold() == before["name"].casefold()
        ):
            before["binding_status"] = after["binding_status"]
            before["identity_evidence"]["canonical_name"] = name


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default="HEAD")
    args = parser.parse_args()
    base = subprocess.check_output(
        [
            "git",
            "-C",
            str(ROOT),
            "rev-parse",
            "--verify",
            "--end-of-options",
            args.base + "^{commit}",
        ],
        text=True,
    ).strip()

    def blob(path):
        return subprocess.check_output(
            ["git", "-C", str(ROOT), "show", base + ":" + path]
        )

    pins = next(
        ast.literal_eval(node.value)
        for node in ast.parse(blob(AUTHOR).decode()).body
        if isinstance(node, ast.Assign)
        and any(
            isinstance(t, ast.Name) and t.id == "EVIDENCE_PINS" for t in node.targets
        )
    )
    current = (ROOT / AUTHOR).read_text()
    planned = current
    outputs = {}
    rekeyed = set()
    proposals = str(missing_item_proposals.OUTPUT.relative_to(ROOT))
    for path in (BINDINGS, ELIGIBILITY, proposals):
        old = blob(path)
        filename = Path(path).name
        pin = pins[filename]
        if hashlib.sha256(old).hexdigest() != pin:
            raise ValueError("BINDING_EVIDENCE_BASE_PIN")
        existing = (ROOT / path).read_bytes()
        existing_document = json.loads(existing)
        if path == BINDINGS:
            fresh = binding_evidence.build()
        elif path == ELIGIBILITY:
            fresh = eligibility_evidence.build(existing_document)
        else:
            fresh = missing_item_proposals.build()
        previous = json.loads(old)
        if path == BINDINGS:
            item_facts = previous["inputs"]["item_facts"]
            current_facts = (ROOT / item_facts["path"]).read_bytes()
            # The pin may predate any suffix of the reviewed wiki re-keys.
            for stages in range(1, len(WIKI_REKEYS) + 1):
                historical = historical_wiki_snapshot(current_facts, stages)
                if (
                    historical is not None
                    and hashlib.sha256(historical).hexdigest() == item_facts["sha256"]
                ):
                    prior_digest = item_facts["sha256"]
                    item_facts["sha256"] = hashlib.sha256(current_facts).hexdigest()
                    rekeyed = set(json.loads(current_facts)["records"]) - set(
                        json.loads(historical)["records"]
                    )
                    break
        elif rekeyed and path == ELIGIBILITY:
            # Only a newly indexed, name-matched observation from the verified
            # snapshot can augment an existing canonical identity.
            for before, after in zip(previous["items"], fresh["items"], strict=True):
                if f"oteryn:item.tibia.i{before['client_id']}" in rekeyed:
                    observations = after["identity_evidence"].get("wiki_observations")
                    if observations:
                        before["identity_evidence"].setdefault("wiki_observations", observations)
        elif rekeyed and path == proposals:
            if previous["inputs"]["test_wiki_facts_sha256"] != prior_digest:
                raise ValueError("PROPOSAL_WIKI_BASE_PIN")
            previous["inputs"]["test_wiki_facts_sha256"] = item_facts["sha256"]
        if path == ELIGIBILITY:
            accept_named_items(previous, fresh)
        # Evidence still byte-equal to the Git base names the pre-re-key facts digest.
        verify_reference_only(
            json.loads(old) if existing == old else previous, existing_document
        )
        verify_reference_only(previous, fresh)
        raw = (
            json.dumps(fresh, ensure_ascii=False, sort_keys=path != ELIGIBILITY, indent=2)
            + "\n"
        ).encode()
        digest = hashlib.sha256(raw).hexdigest()
        pattern = r'("' + re.escape(filename) + r'": ")([a-f0-9]{64})(")'
        matches = list(re.finditer(pattern, planned))
        if len(matches) != 1 or matches[0].group(2) not in (
            pin,
            digest,
            hashlib.sha256(existing).hexdigest(),
        ):
            raise ValueError("BINDING_EVIDENCE_CURRENT_PIN")
        planned = re.sub(
            pattern, lambda m, digest=digest: m[1] + digest + m[3], planned
        )
        outputs[path] = raw
    # Every source, reference-only and original-pin proof precedes any write.
    for path, raw in outputs.items():
        (ROOT / path).write_bytes(raw)
    (ROOT / AUTHOR).write_text(planned)
    print(
        "PASS unchanged named bindings; canonical definition digest pin refreshed from Git/source proof"
    )


if __name__ == "__main__":
    main()

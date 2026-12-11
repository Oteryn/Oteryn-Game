"""Refresh only the SOURCE compiler pin after proving all frozen cores unchanged."""
import argparse
import copy
import hashlib
import json
from pathlib import Path

import quest_tree_authoring as tree
import source_fix_guard as guard

COMPILER = 'tools/content-schema/quest-authoring/quest_tree_authoring.py'
# Recognized compiler predecessors from both independently reviewed SOURCE views.
# Every immutable input and frozen SOURCE core is still verified before repinning.
PREVIOUS = {
    '45d5840880648a7e94551ddcb67f6cdf3e0550937a0856a51ab2e95bb338d9fb',
    'f8ed16d80fe61c295989d796a41d86a9e520944bb39651fd60cc79c55005c2ac',
    '2de10695b57d2d95cbf012df84b9a8086539e2d43866b53c18f3e1e75ba5c694',
}


def verify_source_view(root):
    quests = tree.read(root, tree.SOURCE)['quests']
    gates = tree.read(root, tree.GATES)['gates']
    current = tree.build_records(
        quests, tree.claim_catalogue(root),
        {r['quest']: r for r in tree.read(root, tree.READINESS)['quests']},
        gates, tree.read(root, tree.GATE_MANIFEST)['entries'],
        tree.bound_source_data(root, quests, gates))
    index = tree.read(root, tree.DIRECTORY + 'index.json')
    frozen = [copy.deepcopy(r) for path in index['shards']
              for r in tree.read(root, path)['records']
              if r['definition'].get('definition_profile') != 'oteryn_authored_v1']
    for row in frozen:
        row['definition'].pop('oteryn_recipe', None)
    if current != tree.source_projection(root, frozen):
        raise ValueError('ITEMHOLD amendment changes frozen SOURCE cores')


def outputs(root):
    approval = guard.read_json(root / guard.APPROVAL)
    receipt = guard.read_json(root / guard.RECEIPT)
    if receipt['approval']['path'] != guard.APPROVAL:
        raise ValueError('wrong SOURCE approval path')
    guard.verify_file(root, receipt['approval'])
    source_compiler = guard.frozen_compiler_path(root, COMPILER)
    digest = hashlib.sha256((root / source_compiler).read_bytes()).hexdigest()
    for category in ('immutable_inputs', 'compiler_inputs', 'proof_inputs'):
        if approval[category] != receipt[category]:
            raise ValueError('SOURCE approval inputs differ from receipt')
        for descriptor in approval[category]:
            if category == 'compiler_inputs' and descriptor['path'] == COMPILER:
                if descriptor['sha256'] not in PREVIOUS | {digest}:
                    raise ValueError('unrecognized prior SOURCE compiler pin')
            else:
                guard.verify_file(root, descriptor, compiler_input=category == 'compiler_inputs')
    verify_source_view(root)
    for document in (approval, receipt):
        matches = [d for d in document['compiler_inputs'] if d['path'] == COMPILER]
        if len(matches) != 1:
            raise ValueError('SOURCE compiler pin missing or duplicated')
        matches[0]['sha256'] = digest
    encode = lambda value: json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + '\n'
    approval_text = encode(approval)
    receipt['approval']['sha256'] = hashlib.sha256(approval_text.encode()).hexdigest()
    return {guard.APPROVAL: approval_text, guard.RECEIPT: encode(receipt)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[3]
    for path, text in outputs(root).items():
        if args.check:
            if (root / path).read_text() != text:
                raise ValueError('stale ITEMHOLD SOURCE compiler pin: ' + path)
        else:
            (root / path).write_text(text, encoding='utf-8')
    guard.verified_receipt(root)
    print('ITEMHOLD SOURCE compiler pin current; all frozen SOURCE cores unchanged')


if __name__ == '__main__':
    main()

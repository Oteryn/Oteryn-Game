"""P18: carry existing Item Forge owners into the active native provider.

The materialized Item tree owns classification and maximum tier. This overlay
does not infer either from an equipment slot, create identities or admit new
equipment. It projects only already admitted native records. Where their old
equipment metadata is UNKNOWN, retain the accepted Item's explicit pattern,
including every remaining UNKNOWN restriction, so Forge can read its slot.
"""
import argparse
import copy
import csv
import hashlib
import json
from itertools import chain
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
EVIDENCE = Path('tools/content-migration/forge-item-profile-evidence.tsv')
CORRECTIONS = Path('tools/content-migration/forge-item-profile-corrections.json')
NATIVE_FIELDS = ('item_profiles', 'starting_loadout_item_profiles', 'item_profile_updates')


def owners(root):
    result = {}
    for path in sorted((root / 'content/items/definitions').glob('items-*.json')):
        for row in json.loads(path.read_bytes())['records']:
            authoring = row.get('authoring', {})
            if 'forge' not in authoring:
                continue
            identity = row['definition']['identity']
            # The materializer embeds the owner in its definition and omits the
            # redundant `item` field; retained explicit bindings must still agree.
            if (authoring.get('item', identity) != identity
                    or identity['key'] in result):
                raise ValueError('FORGE_NATIVE_OWNER_IDENTITY')
            result[identity['key']] = row
    return result


def project(document, admitted):
    for record in document['records']:
        key = record['production_definition']['production_key']
        owner = admitted.get(key)
        if owner is None:
            if 'forge' in record['authoring']:
                raise ValueError('FORGE_NATIVE_UNOWNED_PROFILE')
            continue
        if 'equipment' not in record['semantics'] and 'forge' not in record['authoring']:
            # A compact record without an equipment fact cannot be worn, so the
            # Forge has nothing to improve on it.
            continue
        identity = owner['definition']['identity']
        if record['production_binding']['target'] != identity:
            raise ValueError('FORGE_NATIVE_BINDING_CONFLICT')
        profile = owner['authoring']['forge']
        existing = record['authoring'].get('forge')
        if existing is not None and existing != profile:
            raise ValueError('FORGE_NATIVE_OWNER_CONFLICT')
        record['authoring']['forge'] = copy.deepcopy(profile)
        equipment = owner['definition']['semantics']['equipment']
        if (record['semantics']['equipment'] == {'state': 'UNKNOWN'}
                and equipment.get('state') == 'KNOWN'):
            record['semantics']['equipment'] = copy.deepcopy(equipment)


def apply_native(root, generated, path, manifest_path, canonical):
    from native_profile_composition import encode_native_profile

    document = json.loads(generated[path])
    project(document, owners(root))
    data = encode_native_profile(document)
    generated[path] = data
    manifest = json.loads(generated[manifest_path])
    manifest['item_profiles']['sha256'] = hashlib.sha256(data).hexdigest()
    generated[manifest_path] = canonical(manifest)


def project_corrections(records, admitted, expected):
    active = {}
    for record in records:
        key = record['production_definition']['production_key']
        if key not in expected:
            continue
        if key in active:
            raise ValueError(f'FORGE_CORRECTION_DUPLICATE:{key}')
        active[key] = record

    rows = []
    for key, profile in expected.items():
        owner = admitted[key]
        record = active[key]
        custody = record['admission']
        equipment = record['semantics']['equipment']
        if (owner['authoring']['forge'] != profile
                or not custody['materializable']
                or custody['stack_class'] != 'NonStackable'
                or equipment['state'] != 'KNOWN'):
            raise ValueError(f'FORGE_CORRECTION_SOURCE_CONFLICT:{key}')
        project({'records': [record]}, {key: owner})
        rows.append({'item': record['production_binding']['target'],
                     'forge': record['authoring']['forge']})
    return rows


def apply_corrections(root, *documents):
    corrections = json.loads((root / CORRECTIONS).read_bytes())
    expected = {row['item']['key']: row['forge'] for row in corrections}
    records = chain.from_iterable(document['records'] for document in documents)
    if project_corrections(records, owners(root), expected) != corrections:
        raise ValueError('FORGE_CORRECTION_BINDING_CONFLICT')


def correction_rows(root):
    with (root / EVIDENCE).open(encoding='utf-8', newline='') as source:
        evidence = list(csv.DictReader((line for line in source if not line.startswith('#')),
                                       delimiter='\t'))
    expected = {}
    for fact in evidence:
        key = f"oteryn:item.tibia.i{int(fact['item_id'])}"
        profile = {field: int(fact[field]) for field in ('classification', 'max_tier')}
        if key in expected or fact['previous'] != 'missing':
            raise ValueError(f'FORGE_CORRECTION_EVIDENCE:{key}')
        expected[key] = profile

    content = root / 'content'
    manifest = json.loads((content / 'spells.manifest.json').read_bytes())
    active = {}
    for field in NATIVE_FIELDS:
        pin = manifest[field]
        raw = (content / pin['path']).read_bytes()
        if hashlib.sha256(raw).hexdigest() != pin['sha256']:
            raise ValueError(f'FORGE_CORRECTION_PROVIDER_PIN:{field}')
        for record in json.loads(raw)['records']:
            key = record['production_definition']['production_key']
            if key in expected:
                active[key] = record  # SRX1 records replace their base records.

    return project_corrections(active.values(), owners(root), expected)


def main():
    parser = argparse.ArgumentParser(description='Generate the sourced native Forge profile rows.')
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--write', action='store_true')
    mode.add_argument('--check', action='store_true')
    args = parser.parse_args()
    rows = correction_rows(ROOT)
    lines = [json.dumps(row, ensure_ascii=False, sort_keys=True, separators=(',', ':'))
             for row in rows]
    generated = ('[\n  ' + ',\n  '.join(lines) + '\n]\n').encode('utf-8')
    path = ROOT / CORRECTIONS
    if args.write:
        path.write_bytes(generated)
    elif not path.is_file() or path.read_bytes() != generated:
        parser.exit(1, f'{CORRECTIONS} is missing or stale\n')
    print(f'{len(rows)} native Forge profile corrections')


if __name__ == '__main__':
    main()

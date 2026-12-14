"""Source-bound portable loot closure for the selected native goal creatures.

Reuse the accepted encounter loot/source importer. Canonical physical and combat
facts win; unknown custody, motion, charges and temporal fields require the exact
pinned XML/client/binding proof. Fresh nonstackable loot uses the existing full
native definition charge rule; no partial source subtype is rewritten.
"""
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import tarfile

ROOT = Path(__file__).resolve().parents[3]


# Completing these existing personal boss tables admits the outfit tokens.
# Every co-drop must have native custody for the table to settle.
OUTFIT_BOSS_LOOT = {
    12543, 31577, 31578, 31579, 31580, 31581, 31582, 31583,
    39147, 39148, 39149, 39150, 39151, 39152, 39153, 39154, 39177,
    39179, 39180, 39182, 39183, 39185, 39186, 39188, 39543, 39544,
    39545, 50147, 50149, 50188, 50260,
}
MAGMA_BUBBLE_CORPSE = 36847


def refresh_outfit_boss_loot(root, generated, profile_path, manifest_path, canonical):
    """Apply the outfit boss closure while preserving other producers' loot facts."""
    from build_full_spell_artifact import item_facts, native_corpse_capacity

    path = 'tools/content-schema/native-gameplay/loot-tables.json'
    document = json.loads(generated.get(path, (root / path).read_bytes()))
    profiles = {
        row['production_definition']['production_key']: row
        for row in json.loads(generated[profile_path])['records']
    }
    selected_keys = {f'oteryn:item.tibia.i{item}' for item in OUTFIT_BOSS_LOOT}
    corpse_key = f'oteryn:item.tibia.i{MAGMA_BUBBLE_CORPSE}'
    selected_keys.add(corpse_key)
    facts = {row['item']['key']: row for row in document['items'] if row['item']['key'] in selected_keys}
    if facts.keys() != selected_keys:
        raise ValueError('OUTFIT_BOSS_LOOT_CLOSURE_MISSING')
    canonical_facts = item_facts(root / 'content/items/definitions')
    for key, row in facts.items():
        if key == corpse_key:
            capacity = native_corpse_capacity(row['item'], profiles[key], reward_boss=True)
            if capacity != 25:
                raise ValueError('MAGMA_BUBBLE_CORPSE_CAPACITY_DRIFT')
            row.update(materializable=True, container_capacity=capacity)
        else:
            qualified = canonical_facts[key]
            admission = profiles[key]['admission']
            if (qualified['item'] != row['item']
                    or not qualified['materializable']
                    or not admission['materializable']
                    or not {'CharacterInventory', 'Ground'} <= set(admission['legal_destinations'])):
                raise ValueError('OUTFIT_BOSS_LOOT_YIELD_NOT_ADMITTED:' + key)
            row.update(qualified)
    raw = canonical(document)
    generated[path] = raw
    manifest = json.loads(generated[manifest_path])
    manifest['loot_tables']['sha256'] = hashlib.sha256(raw).hexdigest()
    generated[manifest_path] = canonical(manifest)


def importer(root):
    sys.path.insert(0, str(root / 'tools/content-migration'))
    import encounter_loot_item_admissions
    return encounter_loot_item_admissions


def selected(root=ROOT, creatures=None):
    default = creatures is None
    if default:
        from native_goal_corpse_items import covered_creatures
        creatures = covered_creatures(root)
    document = json.loads((root / 'tools/content-schema/native-gameplay/loot-tables.json').read_bytes())
    tables = {r['identity']['key']: r for r in document['tables']}
    keys, found = set(), set()
    def visit(entries):
        for entry in entries:
            item = entry['item']
            if item['family'] != 'Item' or item['revision'] != 'definition-r1' or not item['key'].startswith('oteryn:item.tibia.i'):
                raise ValueError('NATIVE_GOAL_LOOT_ITEM_IDENTITY')
            keys.add(int(item['key'].rsplit('.i', 1)[1]))
            visit(entry.get('children', []))
    for row in document['creature_loot']:
        if row['creature']['key'] not in creatures:
            continue
        if row['creature']['key'] in found or row['creature']['family'] != 'Creature':
            raise ValueError('NATIVE_GOAL_LOOT_CREATURE_BINDING')
        found.add(row['creature']['key'])
        if row['loot'] is not None:
            table = tables[row['loot']['key']]
            if table['identity'] != row['loot']:
                raise ValueError('NATIVE_GOAL_LOOT_TABLE_BINDING')
            visit(table['entries'])
    if found != creatures or not 1 <= len(keys) <= 512:
        raise ValueError('NATIVE_GOAL_LOOT_BOUND')
    return keys | OUTFIT_BOSS_LOOT if default else keys


def alternate_xml(root):
    with tarfile.open(root / 'tools/content-schema/quest-authoring/samples/donor-source/corpus.tar.gz') as archive:
        manifest = json.load(archive.extractfile('corpus-manifest.json'))
        rows = [r for r in manifest['files'] if r['source'] == 'crystal-summer'
                and r['revision'] == '00ce02a57ca5a12e48f32a3476e37471167e4c3f'
                and r['path'] == 'data/items/items.xml']
        if len(rows) != 1 or rows[0]['sha256'] != '13a8773e34085daad1a716465c0510060d1f2255c4bc69995fd160c8b4afcece':
            raise ValueError('NATIVE_GOAL_TROPHY_SOURCE')
        row = rows[0]
        raw = archive.extractfile(row.get('blob_path', row.get('cache_path'))).read()
        if hashlib.sha256(raw).hexdigest() != row['sha256']:
            raise ValueError('NATIVE_GOAL_TROPHY_SOURCE_BYTES')
        return raw


def profiles(root, ids):
    source = importer(root)
    regular = ids - {44158}
    result = source.facts(root, regular, allow_containers=True) if regular else {}
    if 44158 in ids:
        result.update(source.facts(root, {44158}, allow_containers=True, xml_override=alternate_xml(root)))
    return result


def overlay_pinned_definitions(root, keys):
    """Committed definitions of selected Items that another Item overlay pins."""
    pinned = set()
    for path in sorted((root / 'tools/content-schema/native-gameplay').glob('*.json')):
        document = json.loads(path.read_bytes())
        if not isinstance(document, dict) or 'canonical_inputs' not in document:
            continue
        pinned.update(r['production_definition']['production_key']
                      for r in document.get('records', [])
                      if isinstance(r, dict) and 'production_definition' in r)
        pinned.update(row['key'] for row in document['canonical_inputs']
                      if isinstance(row, dict) and 'key' in row)
    wanted = pinned & keys
    if not wanted:
        return {}
    import subprocess
    listing = subprocess.run(['git', '-C', str(root), 'ls-tree', '--name-only', 'HEAD',
                              'content/items/definitions/'], check=True,
                             capture_output=True, text=True).stdout.split()
    result = {}
    for shard in listing:
        if not Path(shard).name.startswith('items-'):
            continue
        raw = subprocess.run(['git', '-C', str(root), 'show', f'HEAD:{shard}'], check=True,
                             capture_output=True).stdout
        for row in json.loads(raw)['records']:
            if row['definition']['identity']['key'] in wanted:
                result[row['definition']['identity']['key']] = row['definition']
    return result


def apply_admissions(definitions, root=ROOT):
    definitions = list(definitions)
    selected_keys = {f'oteryn:item.tibia.i{i}' for i in selected(root)}
    # Existing qualified Items retain every field. Only the missing closure is authored.
    pending = [d for d in definitions if d['identity']['key'] in selected_keys and not d.get('materializable', False)]
    if pending:
        planned = copy.deepcopy(pending)
        source = importer(root)
        import grizzly_shop_profiles as shop
        from quest_reward_item_semantics import NATIVE_FULL_CHARGE_DEFAULTS
        # Shop custody is already source-qualified. Reuse its admission without
        # rewriting the separate frozen charge and temporal SOURCE witnesses.
        shop_keys = {r['production_definition']['production_key'] for r in
                     json.loads((root / shop.PATH).read_bytes())['records']}
        for alternate in (False, True):
            for source_core in (False, True):
                group = [d for d in planned if d['identity']['key'].endswith('.i44158') == alternate
                         and (d['identity']['key'] not in shop_keys) == source_core]
                if group:
                    ids = {int(d['identity']['key'].rsplit('.i', 1)[1]) for d in group}
                    source.apply_admissions(group, root, ids, source_core=source_core,
                        xml_override=alternate_xml(root) if alternate else None)
        # A fact another overlay already pins keeps its committed value; the loot
        # closure fills only facts that are still UNKNOWN there.
        committed = overlay_pinned_definitions(root, {d['identity']['key'] for d in pending})
        for definition, replacement in zip(pending, planned):
            pinned = committed.get(definition['identity']['key'])
            if pinned is not None:
                for group, value in pinned['semantics'].items():
                    if (value == {'state': 'UNKNOWN'}
                            and replacement['semantics'].get(group) != value):
                        replacement['semantics'][group] = copy.deepcopy(definition['semantics'][group])
            # The reward owner qualified the exact charge count for these
            # Items. A loot admission does not fill its unowned timer state.
            if (definition['identity']['key'] in NATIVE_FULL_CHARGE_DEFAULTS
                    and replacement['semantics']['temporal']['state'] == 'NOT_APPLICABLE'):
                replacement['semantics']['temporal'] = definition['semantics']['temporal']
            definition.clear()
            definition.update(replacement)


def admit_native(root, generated, profile_path, manifest_path, order, canonical, *, item_ids=None, qualified_profiles=None):
    keys = {f'oteryn:item.tibia.i{i}' for i in (selected(root) if item_ids is None else item_ids)}
    definitions = {}
    for path in (root / 'content/items/definitions').glob('items-*.json'):
        for row in json.loads(path.read_bytes())['records']:
            definition = row['definition']
            if definition['identity']['key'] in keys:
                definitions[definition['identity']['key']] = definition
    if set(definitions) != keys or any(not d['materializable'] for d in definitions.values()):
        raise ValueError('NATIVE_GOAL_LOOT_CANONICAL_CLOSURE')
    source = importer(root)
    observed_profiles = profiles(root, {int(key.rsplit('.i', 1)[1]) for key in keys}) if qualified_profiles is None else qualified_profiles
    if set(observed_profiles) != keys:
        raise ValueError('NATIVE_GOAL_LOOT_SOURCE_PROFILE_SET')
    if any(profile['production_definition'] != dict(family='Item', production_key=key, revision_ref='definition-r1')
           for key, profile in observed_profiles.items()):
        raise ValueError('NATIVE_GOAL_LOOT_SOURCE_PROFILE_IDENTITY')
    document = json.loads(generated[profile_path])
    for key in sorted(keys):
        definition, observed = definitions[key], observed_profiles[key]
        present = [r for r in document['records'] if r['production_definition']['production_key'] == key]
        if len(present) > 1:
            raise ValueError('NATIVE_GOAL_LOOT_DUPLICATE_PROFILE')
        if present:
            record = present[0]
            if record['production_binding'] != observed['production_binding']:
                raise ValueError('NATIVE_GOAL_LOOT_BINDING_CONFLICT')
        else:
            record = copy.deepcopy(observed)
            document['records'].append(record)
        existing_admitted = bool(present) and record['admission']['materializable']
        import questpc2_loot_speed_facts
        questpc2_loot_speed_facts.retain(record, observed)
        charge_fields = [d.get('charges', {'state': 'UNKNOWN'}) for d in
                         (definition['semantics'], record['semantics'], observed['semantics'])]
        if any(field.get('state') == 'KNOWN' for field in charge_fields) and not (
                charge_fields[0] == charge_fields[1] == charge_fields[2]):
            raise ValueError('NATIVE_GOAL_LOOT_EXACT_CANONICAL_NATIVE_SOURCE_CHARGES')
        for group in ('physical', 'stack', 'container', 'charges', 'temporal'):
            if group in ('charges', 'temporal') and source.accepted.known_conflict(
                    definition['semantics'][group], record['semantics'][group]):
                raise ValueError('NATIVE_GOAL_LOOT_EXACT_CHARGE_OR_TIME_REQUIRED')
            # Existing admitted physical facts belong to their original owner.
            # Canonical facts fill unknowns; this loot closure cannot retune them.
            primary, fallback = (record['semantics'][group], definition['semantics'][group]) \
                if group == 'physical' and existing_admitted else \
                (definition['semantics'][group], record['semantics'][group])
            record['semantics'][group] = source.accepted.accepted_first(primary, fallback)
        record['admission'] = dict(materializable=True, stack_class=definition['stack_class'],
                                  legal_destinations=['CharacterInventory', 'Ground'])
    document['records'].sort(key=order)
    raw = canonical(document)
    generated[profile_path] = raw
    manifest = json.loads(generated[manifest_path])
    manifest['item_profiles']['sha256'] = hashlib.sha256(raw).hexdigest()
    generated[manifest_path] = canonical(manifest)

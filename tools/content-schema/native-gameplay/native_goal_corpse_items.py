"""Exact native-goal corpse closure, reusing the existing Ground-only corpse owner.

Pinned XML supplies capacities, durations, decay edges and explicit late-stage
weights. Missing weights use the existing non-pickupable Game corpse policy0.
WorldObject movement/corpse identity and canonical known facts remain binding.
The native record also carries its source classification and collision facts
(appearance unpass/unsight as captured on the WorldObject), which the runtime
corpse Ground read requires for every decay stage.
"""
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[3]
GOALS = 'tools/content-schema/quest-authoring/samples/native-kill-goals.json'
CREATURES = 'content/creatures/definitions/spell-native-profiles.json'
GROUPS = ('physical', 'stack', 'container', 'temporal')
BONELORD = 'oteryn:creature.bonelord'
RAT = 'oteryn:creature.rat'
RAT_CORPSE = 5964


def module(name, root):
    spec = importlib.util.spec_from_file_location(name, root / 'tools/content-schema/native-gameplay' / (name + '.py'))
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


def bank_robbery_creatures(root):
    robbery = json.loads((root / 'content/encounters/mini-world-changes/index.json').read_bytes())['bank_robbery']
    return {city['robber'] for city in robbery['cities']}


def covered_creatures(root):
    goals = json.loads((root / GOALS).read_bytes())['goals']
    return {o['creature'] for g in goals for o in g['origins']} | bank_robbery_creatures(root)


def policies(root=ROOT, *, creatures=None):
    # Crystal201189f action_boss.lua:4 requires the fresh Koshei corpse.
    roots = {7535} if creatures is None else set()
    if creatures is None:
        # MP09 settles a real Bonelord kill through the ordinary corpse owner.
        creatures = covered_creatures(root) | {BONELORD, RAT, 'oteryn:creature.magma_bubble'}
    raw = (root / CREATURES).read_bytes()
    manifest = json.loads((root / 'content/spells.manifest.json').read_bytes())
    if hashlib.sha256(raw).hexdigest() != manifest['creature_profiles']['sha256']:
        raise ValueError('NATIVE_GOAL_CREATURE_PROFILE_PIN')
    for creature in creatures:
        rows = [r['profile'] for r in json.loads(raw)['records'] if r['profile']['target']['key'] == creature]
        if len(rows) != 1:
            raise ValueError('NATIVE_GOAL_CREATURE_IDENTITY')
        corpse = rows[0]['data']['profile']['details']['corpse_item']
        if corpse['family'] != 'Item' or corpse['revision'] != 'definition-r1' or not corpse['key'].startswith('oteryn:item.tibia.i'):
            raise ValueError('NATIVE_GOAL_CORPSE_IDENTITY')
        roots.add(int(corpse['key'].rsplit('.i', 1)[1]))
    # The q115 Nightmare Isles kill goals (choking fear, retching horror, silencer,
    # terrorsleep) bring the admitted corpse roots to 17.
    if not 1 <= len(roots) <= 17:
        raise ValueError('NATIVE_GOAL_CORPSE_BOUND')
    source = module('encounter_corpse_items', root)
    result = source.source_policies(root, tuple(sorted(roots)), explicit_weights=True)
    nodes = {int(n.get('id')): n for n in ET.fromstring((root / source.XML).read_bytes()) if n.get('id')}
    weights = {}
    for item in result:
        values = [a.get('value') for a in nodes[item] if a.get('key', '').lower() == 'weight']
        if len(values) > 1:
            raise ValueError('NATIVE_GOAL_CORPSE_WEIGHT_DUPLICATE')
        weight = int(values[0]) if values else 0
        if not 0 <= weight <= 2**63 - 1:
            raise ValueError('NATIVE_GOAL_CORPSE_WEIGHT_BOUND')
        weights[item] = weight
    if RAT_CORPSE in result:
        # The Rat article links Dead Rat (TIBIAWIKI_STRUCTURED, 2023-10-21),
        # which verifies 5 min / 5 min / 60 s and 63 / 44 / 30 oz.
        # The pinned Canary chain in encounter_corpse_items supplies the
        # IDs and initial 10 s stage. Keep the authored D137 capacity of 16.
        _, duration, target = result[RAT_CORPSE]
        result[RAT_CORPSE] = (16, duration, target)
        if [result[item][1:] for item in (3994, 3995, 3996)] != [
                (300_000, 3995), (300_000, 3996), (60_000, None)]:
            raise ValueError('RAT_CORPSE_GLOBAL_DECAY_CONFLICT')
        weights[3996] = 3000
    return result, weights


def compatible(accepted, observed):
    if isinstance(accepted, dict):
        return accepted.get('state') == 'UNKNOWN' or isinstance(observed, dict) and all(
            k in observed and compatible(v, observed[k]) for k, v in accepted.items())
    return accepted == observed


def apply_admissions(definitions, root=ROOT):
    portable = module('questpc2_portable_corpse_facts', root).profiles(root)
    definitions = list(definitions)
    indexed = {d['identity']['key']: d for d in definitions}
    if len(indexed) != len(definitions):
        raise ValueError('NATIVE_GOAL_CORPSE_DUPLICATE_ITEM')
    values, weights = policies(root)
    wanted = {f'oteryn:item.tibia.i{i}' for i in values}
    objects = world_objects(root, wanted)
    builder = module('primal_corpse_items', root)
    replacements = []
    for item, (capacity, duration, target) in values.items():
        key = f'oteryn:item.tibia.i{item}'
        definition, world = indexed[key], objects[key]
        movable = world['movable']
        if (world['provenance']['item_pointer'] != definition['identity']
                or world['kind'] != {'state': 'KNOWN', 'value': 'corpse'}
                or world['corpse']['corpse'] != {'state': 'KNOWN', 'value': True}
                or world['corpse']['player_corpse'] != {'state': 'KNOWN', 'value': False}
                or movable.get('state') != 'KNOWN' or type(movable.get('value')) is not bool):
            raise ValueError('NATIVE_GOAL_CORPSE_WORLDOBJECT_PROOF')
        observed = builder.corpse_definition(definition, capacity, duration, target, movable['value'], weights[item])
        if key in portable:
            for field in ('movable', 'weight'):
                if (observed['semantics']['physical']['value'][field]
                        != portable[key]['semantics']['physical']['value'][field]):
                    raise ValueError('NATIVE_GOAL_CORPSE_PORTABLE_PHYSICAL_CONFLICT')
            for group in ('physical', 'container'):
                observed['semantics'][group] = copy.deepcopy(portable[key]['semantics'][group])
        replacement = copy.deepcopy(definition)
        accepted_semantics = definition.get('semantics', {})
        replacement.setdefault('semantics', copy.deepcopy(observed['semantics']))
        for group in GROUPS:
            accepted = accepted_semantics.get(group, {'state': 'UNKNOWN'})
            if item == RAT_CORPSE and group == 'temporal':
                # Accept the pre-chain D113 policy as the materializer input.
                legacy = builder.corpse_definition(definition, capacity, 60_000, None,
                                                    movable['value'])['semantics']['temporal']
                if accepted == legacy:
                    accepted = observed['semantics'][group]
            if not compatible(accepted, observed['semantics'][group]):
                raise ValueError('NATIVE_GOAL_CORPSE_KNOWN_FACT_CONFLICT')
            replacement['semantics'][group] = observed['semantics'][group]
        replacement['materializable'] = True
        replacement['stack_class'] = 'NonStackable'
        replacements.append((definition, replacement))
    for definition, replacement in replacements:
        definition.clear()
        definition.update(replacement)


def world_objects(root, wanted):
    objects = {}
    for path in (root / 'content/world/objects').glob('objects-*.json'):
        for row in json.loads(path.read_bytes())['records']:
            pointer = row.get('provenance', {}).get('item_pointer')
            if pointer and pointer['key'] in wanted:
                if pointer['key'] in objects:
                    raise ValueError('NATIVE_GOAL_CORPSE_DUPLICATE_OBJECT')
                objects[pointer['key']] = row
    return objects


def known(field, code):
    if not isinstance(field, dict) or field.get('state') != 'KNOWN' or type(field.get('value')) is not bool:
        raise ValueError(code)
    return field['value']


def source_facts(record, world, node):
    """Mirror build_source_item_profiles.profile for an XML/DAT corpse stage.

    Crystal ItemType: blockSolid is DAT unpass, blockProjectile is DAT unsight
    unless items.xml overrides it, and an untyped container is CONTAINER.
    The classification only fills an UNKNOWN one; both kinds are non-field.
    """
    attributes = {a.get('key', '').lower() for a in node.findall('attribute')}
    if attributes & {'type', 'field', 'blockprojectile', 'blocksolid'}:
        raise ValueError('NATIVE_GOAL_CORPSE_SOURCE_OVERRIDE')
    collision = world['collision']
    solid = known(collision['blocks_movement'], 'NATIVE_GOAL_CORPSE_COLLISION_PROOF')
    projectile = known(collision['blocks_sight'], 'NATIVE_GOAL_CORPSE_COLLISION_PROOF')
    movable = known(record['semantics']['physical']['value']['movable'], 'NATIVE_GOAL_CORPSE_PHYSICAL_PROOF')
    if collision['blocks_projectile'] not in ({'state': 'UNKNOWN'}, {'state': 'KNOWN', 'value': projectile}):
        raise ValueError('NATIVE_GOAL_CORPSE_COLLISION_PROOF')
    container = record['semantics']['container']
    item_type = {'state': 'KNOWN', 'value': 'CONTAINER'} if container.get('state') == 'KNOWN' else {'state': 'NOT_APPLICABLE'}
    classification = {'state': 'KNOWN', 'value': {'item_type': item_type, 'capabilities': {'state': 'UNKNOWN'}}}
    return classification, {'blocks_movement': solid, 'blocks_projectile': projectile,
                            'immovable_block_solid': solid and not movable}


def admit_native(root, generated, profile_path, manifest_path, order, canonical):
    portable = module('questpc2_portable_corpse_facts', root).profiles(root)
    from ordinary_corpse_profiles import GROUND_CORPSE_ADMISSION, inherited_portable_stage_ids
    portable_stages = set(inherited_portable_stage_ids(root))
    carried = {**GROUND_CORPSE_ADMISSION, 'legal_destinations': ['CharacterInventory', 'Ground']}
    values, _ = policies(root)
    wanted = {f'oteryn:item.tibia.i{i}' for i in values}
    objects = world_objects(root, wanted)
    nodes = {int(n.get('id')): n for n in ET.fromstring(
        (root / module('encounter_corpse_items', root).XML).read_bytes()) if n.get('id')}
    definitions = {}
    for path in (root / 'content/items/definitions').glob('items-*.json'):
        for row in json.loads(path.read_bytes())['records']:
            definition = row['definition']
            if definition['identity']['key'] in wanted:
                if definition['identity']['key'] in definitions:
                    raise ValueError('NATIVE_GOAL_CORPSE_DUPLICATE_ITEM')
                definitions[definition['identity']['key']] = definition
    expected = copy.deepcopy(list(definitions.values()))
    apply_admissions(expected, root)
    if {d['identity']['key']: d for d in expected} != definitions:
        raise ValueError('NATIVE_GOAL_CORPSE_CANONICAL_ADMISSION_REQUIRED')
    bindings = json.loads((root / 'imports/crystalserver/bindings/items.json').read_bytes())['bindings']
    document = json.loads(generated[profile_path])
    for key in sorted(wanted):
        definition = definitions[key]
        exact = [b for b in bindings if b['target'] == definition['identity'] and b['disposition'] == 'EXACT']
        if len(exact) != 1:
            raise ValueError('NATIVE_GOAL_CORPSE_BINDING_PROOF')
        present = [r for r in document['records'] if r['production_definition']['production_key'] == key]
        if len(present) > 1:
            raise ValueError('NATIVE_GOAL_CORPSE_DUPLICATE_PROFILE')
        if key in portable and not present:
            raise ValueError('NATIVE_GOAL_CORPSE_PORTABLE_PROFILE_REQUIRED')
        semantics = definition['semantics']
        admission = GROUND_CORPSE_ADMISSION
        if present:
            record = present[0]
            if record['production_binding'] != exact[0]:
                raise ValueError('NATIVE_GOAL_CORPSE_PROFILE_BINDING')
            if key in portable:
                source = portable[key]
                if (record['admission'] != source['admission']
                        or any(not compatible(record['semantics'][group], source['semantics'][group])
                               for group in GROUPS)):
                    raise ValueError('NATIVE_GOAL_CORPSE_PORTABLE_SOURCE_CONFLICT')
                continue
            # A completed Crystal decay stage retains the custody applied by the
            # later ordinary-corpse producer when this admission is replayed.
            if int(exact[0]['external_id']) in portable_stages and record['admission'] == carried:
                semantics = copy.deepcopy(semantics)
                physical = semantics['physical']['value']
                if (physical['movable'] != {'state': 'KNOWN', 'value': True}
                        or physical['pickupable'] != {'state': 'KNOWN', 'value': False}):
                    raise ValueError('NATIVE_GOAL_CORPSE_NATIVE_FACT_CONFLICT')
                physical['pickupable'] = {'state': 'KNOWN', 'value': True}
                admission = carried
            for group in GROUPS:
                if not compatible(record['semantics'][group], semantics[group]):
                    raise ValueError('NATIVE_GOAL_CORPSE_NATIVE_FACT_CONFLICT')
        else:
            record = dict(authoring=dict(item=definition['identity']), semantics=copy.deepcopy(definition['semantics']),
                          attributes=dict(speed_bonus=0), production_definition=dict(family='Item', production_key=key, revision_ref=definition['identity']['revision']),
                          production_binding=exact[0], production_binding_qualification=None)
            document['records'].append(record)
        for group in GROUPS:
            record['semantics'][group] = copy.deepcopy(semantics[group])
        record['admission'] = copy.deepcopy(admission)
        if key not in objects or objects[key]['provenance']['item_pointer'] != definition['identity']:
            raise ValueError('NATIVE_GOAL_CORPSE_WORLDOBJECT_PROOF')
        classification, collision = source_facts(record, objects[key], nodes[int(key.rsplit('.i', 1)[1])])
        # A known classification may come from the DAT container flag, which
        # the XML capacity policy does not carry (terminal4027); keep it.
        if record['semantics'].get('classification', {'state': 'UNKNOWN'}) == {'state': 'UNKNOWN'}:
            record['semantics']['classification'] = classification
        for name, value in collision.items():
            if record['attributes'].setdefault(name, value) != value:
                raise ValueError('NATIVE_GOAL_CORPSE_NATIVE_FACT_CONFLICT')
    document['records'].sort(key=order)
    raw = canonical(document)
    generated[profile_path] = raw
    manifest = json.loads(generated[manifest_path])
    manifest['item_profiles']['sha256'] = hashlib.sha256(raw).hexdigest()
    generated[manifest_path] = canonical(manifest)
    return wanted

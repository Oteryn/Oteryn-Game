#!/usr/bin/env python3
"""Compose explicit local NativeGameplayInput file pins, without activating content.

The native compiler remains the authority for typed qualification. The producer
preserves source DefinitionRefs and exact provider UTF8 bytes; its separate proof
reports retained dependency references, including unresolved source operations.
Original Lua, DAT, XML, OTBM and client assets are never copied into the output.
"""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / 'tools/content-migration'))
from native_profile_composition import MAX_ITEM_PROFILE_BYTES, require_item_record_bound

NATIVE = ROOT / 'tools/content-schema/native-gameplay'
SAMPLES = ROOT / 'tools/content-schema/spell-authoring/samples'
CANARY = '99902524e052f37574194466c2949c576e4ab269'
CRYSTAL = 'ff7ede593c69d4c658b382c97443e8155926924a'
FORMAL = '47dfd51f45280a59a1d3e50ba7edd573d7234446'
VOCATIONS = ('druid', 'knight', 'monk', 'paladin', 'sorcerer')
LIMITS = {'catalog': 32 * 1024**2, 'source_selection': 256 * 1024,
          'creature_profiles': 8 * 1024**2, 'presentation_profiles': 8 * 1024**2,
          'item_profiles': MAX_ITEM_PROFILE_BYTES, 'spell_appearances': 8 * 1024**2,
          'build_training': 8 * 1024**2, 'familiar_config': 4096,
          'familiar_defenses': 32 * 1024, 'wheel_profile': 64 * 1024,
          'source_world': 8 * 1024**2, 'progression': 256 * 1024,
          'item_keys': 8 * 1024**2, 'loot_tables': 8 * 1024**2}
ITEM_DEFINITIONS = ROOT / 'content/items/definitions'
ITEM_KEYS = NATIVE / 'item-keys.json'
CREATURE_DEFINITIONS = ROOT / 'content/creatures/definitions'
CREATURE_PROFILES = CREATURE_DEFINITIONS / 'spell-native-profiles.json'
LOOT_DEFINITIONS = ROOT / 'content/loot'
LOOT_TABLES = NATIVE / 'loot-tables.json'
LOOT_RECORDS_MAX = 4096
# The pinned 15.30 client appearances (CIPSOFT_OFFICIAL, imports/official/client-assets/15.30) and
# their market category "Creature Products", the Items Global's Gut Charm counts.
APPEARANCES = ROOT / ('content/assets/files/appearances-'
                      '2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat')
MARKET_CATEGORY_CREATURE_PRODUCTS = 24
# Retain the canonical stack policies qualified for the Arbaziloth and Minotaur loot closures.
QUALIFIED_STACK_YIELDS = {f'oteryn:item.tibia.i{item}' for item in
                          (3043, 7642, 23373, 7643, 23375, 23374, 3041, 3037, 11472)}


def digest(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def encoded(document: dict) -> bytes:
    return (json.dumps(document, ensure_ascii=False, indent=2) + '\n').encode('utf-8')


def read(path: Path) -> tuple[bytes, dict]:
    raw = path.read_bytes()
    return raw, json.loads(raw.decode('utf-8'))


def item_keys(definitions: Path = ITEM_DEFINITIONS) -> bytes:
    """The Item key set of the definition shards (MAP-ITEM-REF-1): one [key, revision] per Item,
    ascending by the key's UTF-8 bytes, so a key's index is its Item compact id."""
    revisions = {}
    for path in sorted(definitions.glob('items-*.json')):
        _, shard = read(path)
        if shard['family'] != 'Item':
            raise ValueError(f'{path.name} is not an Item shard')
        for record in shard['records']:
            ref = record['definition']['identity']
            if ref['family'] != 'Item' or ref['key'] in revisions:
                raise ValueError(f"Item record family, or an Item key given twice: {ref['key']}")
            revisions[ref['key']] = ref['revision']
    keys = sorted(revisions, key=lambda key: key.encode('utf-8'))
    rows = ',\n'.join(json.dumps([key, revisions[key]], ensure_ascii=False) for key in keys)
    return ('{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[\n' + rows + '\n]}\n').encode('utf-8')


def refresh_item_keys(output: Path = ITEM_KEYS) -> str:
    """Writes the Item key set. It is pinned only beside a progression pin (OTNGP07, D879)."""
    raw = item_keys()
    if len(raw) > LIMITS['item_keys']:
        raise ValueError('Native input exceeds bounded provider size: item_keys')
    output.write_bytes(raw)
    return digest(raw)


def identity(ref: dict) -> tuple[str, str, str]:
    return ref['family'], ref['key'], ref['revision']


def refs(value):
    if isinstance(value, dict):
        if set(value) == {'family', 'key', 'revision'}:
            yield identity(value)
        else:
            for child in value.values():
                yield from refs(child)
    elif isinstance(value, list):
        for child in value:
            yield from refs(child)


def reference(value: tuple) -> dict:
    return dict(zip(('family', 'key', 'revision'), value))


def merged_profiles(familiars: Path) -> tuple[dict, dict, dict]:
    proof_raw, proof = read(familiars / 'familiar-profile-source-proof.json')
    if proof['definition_revision'] != FORMAL or proof['current_revision'] != CANARY:
        raise ValueError('Familiar source revision mismatch')
    unchanged = proof['unchanged_full_definitions']
    expected_paths = {f'data-otservbr-global/monster/familiars/{v}_familiar.lua' for v in VOCATIONS}
    if {row['path'] for row in unchanged} != expected_paths:
        raise ValueError('Familiar definition source set mismatch')
    for row in unchanged:
        if (row['byte_identical'] is not True or row['definition_revision'] != FORMAL
                or row['current_revision'] != CANARY
                or row['definition_git_blob'] != row['current_git_blob']):
            raise ValueError('Familiar unchanged source proof mismatch')
    for name, sha in proof['outputs'].items():
        if digest((familiars / name).read_bytes()) != sha:
            raise ValueError(f'Familiar export pin mismatch: {name}')
    _, creatures = read(familiars / 'familiar-creature-profiles.json')
    _, presentations = read(familiars / 'familiar-presentation-profiles.json')
    expected = {('Creature', f'canary:creature/{v}_familiar', 'canary-47dfd51f') for v in VOCATIONS}
    if {identity(r['profile']['target']) for r in creatures['records']} != expected or len(creatures['records']) != 5:
        raise ValueError('Familiar exact DefinitionRefs mismatch')
    _, base_c = read(NATIVE / 'creature_profiles.json')
    _, base_p = read(NATIVE / 'presentation_profiles.json')
    rats = [r for r in base_c['records'] if identity(r['profile']['target']) == ('Creature', 'canary:creature/rat', 'canary-47dfd51f')]
    if len(rats) != 1:
        raise ValueError('Missing exact Rat source profile')
    rat = rats[0]
    rat_p = [r for r in base_p['records'] if r['target'] == rat['presentation']]
    if len(rat_p) != 1:
        raise ValueError('Missing exact Rat presentation')
    creatures = {'schema': creatures['schema'], 'records': [rat, *creatures['records']]}
    presentations = {'schema': presentations['schema'], 'records': [*rat_p, *presentations['records']]}
    c_ids = [identity(r['profile']['target']) for r in creatures['records']]
    p_ids = [identity(r['target']) for r in presentations['records']]
    if len(set(c_ids)) != 6 or len(set(p_ids)) != 6 or any(identity(r['presentation']) not in p_ids for r in creatures['records']):
        raise ValueError('Creature/presentation closure mismatch')
    return creatures, presentations, proof


def merge_skeleton(creatures, presentations, directory):
    _, proof = read(directory / 'skeleton-profile-source-proof.json')
    if proof['definition_revision'] != FORMAL or proof['current_revision'] != CANARY:
        raise ValueError('Skeleton source revision mismatch')
    rows = proof['unchanged_full_definitions']
    if len(rows) != 1 or rows[0]['path'] != 'data-otservbr-global/monster/undeads/skeleton.lua':
        raise ValueError('Skeleton exact source file mismatch')
    row = rows[0]
    if row['byte_identical'] is not True or row['definition_revision'] != FORMAL or row['current_revision'] != CANARY or row['definition_git_blob'] != row['current_git_blob']:
        raise ValueError('Skeleton full source definition changed')
    for name, sha in proof['outputs'].items():
        if digest((directory/name).read_bytes()) != sha:
            raise ValueError(f'Skeleton export pin mismatch: {name}')
    _, extra = read(directory/'skeleton-creature-profiles.json')
    _, cues = read(directory/'skeleton-presentation-profiles.json')
    if len(extra['records']) != 1 or identity(extra['records'][0]['profile']['target']) != ('Creature', 'canary:creature/skeleton', 'canary-47dfd51f'):
        raise ValueError('Skeleton exact formal DefinitionRef mismatch')
    creatures['records'].extend(extra['records']); presentations['records'].extend(cues['records'])
    if len({identity(row['profile']['target']) for row in creatures['records']}) != 7:
        raise ValueError('Skeleton creature closure duplicate')
    if any(identity(row['presentation']) not in {identity(cue['target']) for cue in presentations['records']} for row in creatures['records']):
        raise ValueError('Skeleton presentation closure missing')
    return proof


def merge_companion_population(creatures, presentations, directory):
    _, proof = read(directory/'companion-population-source-proof.json')
    if proof['source_revision'] != FORMAL or proof['current_revision'] != CANARY:
        raise ValueError('Companion population source pin differs')
    if proof['ordinary_group_can_summon_all'] or proof['ordinary_group_can_convince_all']:
        raise ValueError('Companion population ordinary group bypass is not qualified')
    for name, sha in proof['outputs'].items():
        if digest((directory/name).read_bytes()) != sha:
            raise ValueError('Companion population source export digest differs')
    for row in proof['unchanged_full_definitions']:
        if row['byte_identical'] is not True or row['definition_revision'] != FORMAL or row['current_revision'] != CANARY or row['definition_git_blob'] != row['current_git_blob']:
            raise ValueError('Companion population full Lua blob differs')
        if row['source_initial_health'] != row['source_maximum_health']:
            raise ValueError('Companion population source initial health differs from maximum')
    for row in proof.get('unchanged_foreign_definitions', []):
        if row['canonical_target'] != {'family':'Creature','key':'oteryn:creature.stag','revision':'definition-r1'} or row['current_revision'] != CRYSTAL or row['definition_revision'] != '00ce02a57ca5a12e48f32a3476e37471167e4c3f' or row['byte_identical'] is not True or row['definition_git_blob'] != row['current_git_blob'] or row['source_initial_health'] != row['source_maximum_health']:
            raise ValueError('Crystal Stag exact source identity/blob/initial health differs')
    _, extra = read(directory/'companion-population-creature-profiles.json')
    _, cues = read(directory/'companion-population-presentation-profiles.json')
    bindings = {identity(b['target']): b for b in proof['exact_source_bindings']}
    existing = {identity(row['profile']['target']) for row in creatures['records']}
    for row in extra['records']:
        ref = identity(row['profile']['target'])
        if ref in existing or ref not in bindings or bindings[ref]['disposition'] != 'EXACT':
            raise ValueError('Companion population exact source identity was duplicated/substituted')
        flags = row['profile']['data']['profile']['details']['summoning']
        if not (flags['summonable'] or flags['convinceable']) or 'mana_cost' not in flags:
            raise ValueError('Companion population source eligibility/cost is missing')
        existing.add(ref)
    creatures['records'].extend(extra['records']); presentations['records'].extend(cues['records'])
    if len(extra['records']) != proof['added_creature_count']:
        raise ValueError('Companion population source count differs')
    if any(identity(row['presentation']) not in {identity(cue['target']) for cue in presentations['records']} for row in creatures['records']):
        raise ValueError('Companion population exact presentation closure is missing')
    return proof


def qualify_missing_companion_audit(directory):
    """Verify complete reexports whose adopted policies exclude acquisition."""
    _, proof = read(directory/'missing-companion-source-proof.json')
    if proof['definition_revision'] != FORMAL or proof['current_revision'] != CANARY:
        raise ValueError('Missing companion audit source pin differs')
    index_raw, index = read(ROOT/'tools/content-schema/monster-authoring/samples/population-bundles-canary-47dfd51f.json')
    if digest(index_raw) != proof['formal_population_index_sha256']:
        raise ValueError('Missing companion formal census digest differs')
    for row in proof['reference_captures']:
        if digest((ROOT/row['path']).read_bytes()) != row['sha256']:
            raise ValueError('Missing companion adopted capture digest differs')
    for name, sha in proof['outputs'].items():
        if digest((directory/name).read_bytes()) != sha:
            raise ValueError('Missing companion source export digest differs')
    _, profiles = read(directory/'missing-companion-creature-profiles.json')
    if len(profiles['records']) != 6 or proof['normalized_eligible_count'] != 0:
        raise ValueError('Missing companion audit count/eligibility differs')
    by_identity = {identity(r['profile']['target']):r for r in profiles['records']}
    indexed = {r['file']:r['sha256'] for r in index['monsters']}
    for row in proof['unchanged_full_definitions']:
        if row['byte_identical'] is not True or row['definition_git_blob'] != row['current_git_blob']:
            raise ValueError('Missing companion full Lua blob differs')
        file = row['path'].removeprefix('data-otservbr-global/monster/').removesuffix('.lua')
        if indexed[file] != row['formal_bundle_sha256'] or not row['population_census_sha256_matched']:
            raise ValueError('Missing companion formal bundle differs from census')
        slug = row['canonical_target']['key'].rsplit('/',1)[-1]
        bundle_hash = hashlib.sha256()
        for name in ('monster.json','dependencies.json','catalog.json','manifest.json'):
            raw = (directory/'formal-bundles'/slug/name).read_bytes()
            bundle_hash.update(f'{name}\0{len(raw)}\0'.encode('ascii')+raw)
        if bundle_hash.hexdigest() != row['formal_bundle_sha256']:
            raise ValueError('Missing companion actual bundle bytes differ from census')
        flags = by_identity[identity(row['canonical_target'])]['profile']['data']['profile']['details']['summoning']
        if flags != row['normalized_summoning'] or flags['summonable'] or flags['convinceable']:
            raise ValueError('Missing companion normalized exclusion was substituted')
    return proof


def checked_boss_corpse_capture():
    """Bind the Elder extension to the complete current source corpse cohort."""
    sys.path.insert(0, str(ROOT/'tools/content-migration'))
    import boss_corpse_profiles as corpses
    import boss_corpse_terminal_reference as terminal
    raw, capture = read(ROOT/corpses.PATH)
    sources = [{'repository': 'zimbadev/crystalserver', 'revision': corpses.PIN,
                'path': path, 'sha256': sha}
               for path, sha in {**corpses.SOURCE_HASHES, **terminal.EXTRA_SOURCES}.items()]
    if (json.loads((ROOT/corpses.PIN_PATH).read_bytes()) != {
            'path': corpses.PATH, 'sha256': digest(raw)}
            or capture['schema'] != corpses.SCHEMA
            or capture['source_revision'] != corpses.PIN
            or capture['sources'] != sources
            or capture['roots'] != sorted(corpses.ROOT_IDS)
            or len(capture['decay_chains']) != 56
            or len(capture['records']) != 203):
        raise ValueError('Elder terminal source capture authority mismatch')
    chains = capture['decay_chains']
    if any(not isinstance(chain, list) or not 1 <= len(chain) <= 8
           or any(type(item) is not int for item in chain)
           or len(set(chain)) != len(chain) for chain in chains):
        raise ValueError('Elder terminal source capture authority mismatch')
    wanted = {item for chain in chains for item in chain}
    identifiers = [row['production_binding']['external_id'] for row in capture['records']]
    if ([chain[0] for chain in chains] != capture['roots']
            or len(wanted) != 203 or len(set(identifiers)) != 203
            or set(identifiers) != {str(item) for item in wanted}):
        raise ValueError('Elder terminal source capture authority mismatch')
    return capture


def qualify_item_closure(catalog, provider):
    """Exact authored refs plus independent SourceIdentityBinding/definition match.

    Source namespace and actual production identities are independently qualified;
    a numeric key or a revised authored label alone grants no Item authority.
    """
    requested = {ref for ref in refs(catalog['bundles']) if ref[0] == 'Item'}
    if not requested:
        return {'item_ref_count': 0, 'exact_used_bindings': []}
    from build_spell_item_identities import BINDINGS, binding_index
    raw = BINDINGS.read_bytes(); bindings = binding_index(raw)
    packet_path = ROOT/'tools/content-schema/native-gameplay/candidate-bindings/spell-items-candidate.json'
    packet_raw, packet = read(packet_path)
    if packet['qualification']['source_revision'] != CANARY or len(packet['bindings']) != 1:
        raise ValueError('Actual Item40450 complete source packet mismatch')
    indexed = {identity(row['authoring']['item']): row for row in provider['records']}
    if len(indexed) != len(provider['records']):
        raise ValueError('Duplicate authored Item provider identity')
    # Bounded source-qualified references declared in the canonical graph.
    # Their binding packet grants no custody authority without the complete
    # native profile, which must match the source capture byte-for-byte in data.
    sys.path.insert(0, str(ROOT/'tools/content-migration'))
    import boss_reward_yield_profiles as boss_rewards
    extra_bindings, extra_packet = boss_rewards.binding_extension(ROOT)
    extra_raw, extra_profiles = read(ROOT/boss_rewards.PATH)
    if json.loads((ROOT/boss_rewards.PIN_PATH).read_bytes()) != {
            'path': boss_rewards.PATH, 'sha256': digest(extra_raw)}:
        raise ValueError('Boss reward Item source capture pin mismatch')
    extra_records = {row['production_binding']['external_id']: row
                     for row in extra_profiles['records']
                     if row['production_binding']['external_id'] in extra_bindings}
    if set(extra_records) != set(extra_bindings) or set(extra_bindings) & bindings.keys():
        raise ValueError('Boss reward Item exact binding extension mismatch')
    extra_packets = {identifier: extra_packet for identifier in extra_bindings}
    import boss_movement_item_profiles as boss_movement
    movement_raw, movement_profiles = read(ROOT/boss_movement.PATH)
    movement_packet = boss_movement.packet()
    if (json.loads((ROOT/boss_movement.PIN_PATH).read_bytes()) != {
            'path': boss_movement.PATH, 'sha256': digest(movement_raw)}
            or json.loads((ROOT/boss_movement.PACKET).read_bytes()) != movement_packet
            or movement_profiles['schema'] != 'OTERYN_NATIVE_BOSS_MOVEMENT_ITEMS/v1'
            or movement_profiles['source_revision'] != boss_movement.base.PIN
            or movement_profiles['ids'] != sorted(boss_movement.IDS)
            or len(movement_profiles['records']) != len(boss_movement.IDS)
            or {row['production_binding']['external_id'] for row in movement_profiles['records']}
               != {str(identifier) for identifier in boss_movement.IDS}):
        raise ValueError('Boss movement Item source capture authority mismatch')
    for binding in movement_packet['bindings']:
        identifier = binding['external_id']
        if identifier in bindings or identifier in extra_bindings:
            raise ValueError('Boss movement Item binding conflict')
        extra_bindings[identifier] = binding
        extra_packets[identifier] = movement_packet
    for record in movement_profiles['records']:
        identifier = record['production_binding']['external_id']
        if identifier in extra_records:
            raise ValueError('Boss movement Item source record conflict')
        extra_records[identifier] = record
    import boss_corpse_terminal_reference as corpse_terminal
    terminal_packet = corpse_terminal.checked_packet(ROOT)
    terminal_capture = checked_boss_corpse_capture()
    terminal_records = [record for record in terminal_capture['records']
                        if record['production_binding']['external_id'] == '43666']
    if len(terminal_records) != 1 or len(terminal_packet['bindings']) != 1:
        raise ValueError('Elder terminal exact source cardinality')
    terminal_binding = terminal_packet['bindings'][0]
    if ('43666' in bindings or '43666' in extra_bindings or '43666' in extra_records
            or terminal_records[0]['production_binding'] != terminal_binding):
        raise ValueError('Elder terminal source identity conflict')
    extra_bindings['43666'] = terminal_binding
    extra_packets['43666'] = terminal_packet
    extra_records['43666'] = terminal_records[0]
    qualified = []
    for ref in sorted(requested):
        if ref not in indexed:
            raise ValueError(f'Missing exact authored Item provider reference: {ref}')
        row = indexed[ref]; external = ref[1].removeprefix('candidate:item/')
        exact_extra = external in extra_records and ref == identity(extra_records[external]['authoring']['item'])
        if (ref[2] != 'spell-p2-r21' and not exact_extra) or external == ref[1] or not external.isdigit():
            raise ValueError(f'Wrong Item importer reference: {ref}')
        expected = packet['bindings'][0] if external == '40450' else bindings.get(external, extra_bindings.get(external))
        if not expected or row['production_binding'] != expected:
            raise ValueError(f'Actual SourceIdentityBinding mismatch: {ref}')
        if external == '40450' and row['production_binding_qualification'] != packet:
            raise ValueError('Item40450 full qualification packet was changed or truncated')
        if external in extra_records and (row != extra_records[external]
                or row['production_binding_qualification'] != extra_packets.get(external)):
            raise ValueError('Boss reward Item full source profile was changed or truncated')
        target = expected['target']
        definition = {'family':target['family'], 'production_key':target['key'], 'revision_ref':target['revision']}
        if row['production_definition'] != definition:
            raise ValueError(f'Item production definition/binding mismatch: {ref}')
        qualified.append({'authoring': reference(ref), 'binding': expected, 'production_definition': definition})
    return {'item_ref_count': len(requested), 'binding_table_sha256':digest(raw),
            'complete_canary_candidate_packet_sha256':digest(packet_raw), 'exact_used_bindings':qualified}


def qualify_appearance_closure(creatures, presentations, provider):
    """Every illusionable exact Creature needs its source-qualified Outfit link."""
    current = {identity(row['profile']['target']): row for row in creatures['records']}
    cues = {identity(row['target']): row for row in presentations['records']}
    links = {}
    for row in provider['records']:
        if row['creature'] is None:
            continue
        ref = identity(row['creature'])
        if ref not in current or ref in links:
            raise ValueError('Appearance Creature link is inactive or duplicated')
        creature = current[ref]
        details = creature['profile']['data']['profile']['details']
        if not details['flags']['illusionable']:
            raise ValueError('Appearance authorizes a non-illusionable Creature')
        cue = cues[identity(creature['presentation'])]['data']['profile']
        if cue['asset_binding'] != f'canary.appearance:outfit/{row["look_type"]}':
            raise ValueError('Appearance source Outfit differs from exact Creature Presentation')
        links[ref] = row
    required = {ref for ref, row in current.items()
                if row['profile']['data']['profile']['details']['flags']['illusionable']}
    if required != set(links):
        raise ValueError(f'Missing exact illusionable Creature appearance: {sorted(required-set(links))}')
    return {'illusionable_creature_count': len(required), 'exact_source_links': [
        {'creature': reference(ref), 'look_type': links[ref]['look_type'],
         'source': links[ref]['source'], 'qualification_sha256': links[ref]['qualification_sha256']}
        for ref in sorted(required)]}


def dependency_report(creatures: dict, presentations: dict, familiars: Path, proof: dict, skeleton: Path | None = None, population: Path | None = None) -> dict:
    raw, dependency = read(familiars / 'familiar-dependency-profiles.json')
    declared = {identity(p['target']) for p in dependency['authoring_profiles']}
    records = {identity(r['identity']) for r in dependency['records']}
    if declared != records or len(records) != len(dependency['records']):
        raise ValueError('Familiar dependency declaration mismatch')
    extra_proofs = []
    extra_retained = set()
    record_only = []
    if population:
        extra_raw, extra = read(population/'companion-population-dependency-profiles.json')
        extra_records = {identity(r['identity']) for r in extra['records']}
        extra_profiles = {identity(p['target']) for p in extra['authoring_profiles']}
        if len(extra_records) != len(extra['records']) or not extra_profiles <= extra_records:
            raise ValueError('Companion population source-only declaration carrier differs')
        declared |= extra_records; records |= extra_records
        extra_retained |= set(refs(extra))
        record_only = extra['record_only_dependencies']
        extra_proofs.append({'path':'companion-population-dependency-profiles.json','sha256':digest(extra_raw),
                             'declarations':len(extra_records),'authoring_profiles':len(extra_profiles)})
    if skeleton:
        extra_raw, extra = read(skeleton/'skeleton-dependency-profiles.json')
        extra_declared = {identity(p['target']) for p in extra['authoring_profiles']}
        extra_records = {identity(r['identity']) for r in extra['records']}
        if extra_declared != extra_records or len(extra_records) != len(extra['records']):
            raise ValueError('Skeleton dependency declaration mismatch')
        declared |= extra_declared; records |= extra_records
        extra_retained |= set(refs(extra))
        extra_proofs.append({'path':'skeleton-dependency-profiles.json','sha256':digest(extra_raw),'declarations':len(extra_records)})
    declared |= {identity(r['profile']['target']) for r in creatures['records']}
    declared |= {identity(r['behavior']['target']) for r in creatures['records'] if r.get('behavior')}
    declared |= {identity(r['target']) for r in presentations['records']}
    retained = set(refs(creatures)) | set(refs(presentations)) | set(refs(dependency)) | extra_retained
    unresolved = [row for bundle in proof['bundles'] for row in bundle['unresolved_manifest_rows']]
    unresolved_ids = {identity(row['retained_schedule']['ability']) for row in unresolved}
    absent = retained - declared
    return {'schema': 'OTERYN_FULL_SPELL_SOURCE_CLOSURE_REPORT/v1',
            'dependency_profile_sha256': digest(raw),
            'declared_dependency_count': len(records), 'extra_dependency_sources':extra_proofs,
            'retained_reference_count': len(retained),
            'missing_exact_declarations': [reference(r) for r in sorted(absent)],
            'unresolved_source_operations': unresolved,
            'source_only_custom_ability_refs': [reference(r) for r in sorted(unresolved_ids)],
            'runtime_qualification': 'Native loader qualifies Creature/Behavior/Presentation and optional owner profiles; dependency carrier is a separate source sidecar and does not authorize monster AI.'}


def creature_products(appearances: Path = APPEARANCES) -> set:
    """Client ids of the pinned appearances' market category "Creature Products"."""
    raw = appearances.read_bytes()
    if digest(raw) != appearances.stem.removeprefix('appearances-'):
        raise ValueError('Pinned client appearances differ from their digest')
    sys.path.insert(0, str(ROOT / 'tools/content-schema/item-authoring'))
    from engine_items import load_appearance_objects
    return {number for number, record in load_appearance_objects(raw).items()
            if record.get('flags', {}).get('market.category') == MARKET_CATEGORY_CREATURE_PRODUCTS}


def item_facts(definitions: Path = ITEM_DEFINITIONS, appearances: Path = APPEARANCES) -> dict:
    """Admission facts of every Item definition, by key. The Forge resource's native
    admission is resolved separately below (ARCH-KILL-REWARD-LOGOUT-1 §1.1, CP D929). A
    `oteryn:item.tibia.i<client id>` Item in the client's "Creature Products" market category
    carries `creature_product` (W22b, Gut Charm)."""
    products = creature_products(appearances)
    facts = {}
    for path in sorted(definitions.glob('items-*.json')):
        _, shard = read(path)
        for record in shard['records']:
            definition = record['definition']
            container = definition.get('semantics', {}).get('container', {})
            capacity = container.get('value', {}).get('capacity', {}) if container.get('state') == 'KNOWN' else {}
            charges = definition.get('semantics', {}).get('charges', {})
            charge_count = charges.get('value', {}).get('count', {}) if charges.get('state') == 'KNOWN' else {}
            facts[definition['identity']['key']] = {
                'item': definition['identity'], 'materializable': definition['materializable'] is True,
                'container_capacity': capacity['value'] if capacity.get('state') == 'KNOWN' else None}
            if charge_count.get('state') == 'KNOWN' and charge_count['value'] > 0:
                facts[definition['identity']['key']]['charges'] = charge_count['value']
            if 'charges' in facts[definition['identity']['key']] or definition['identity']['key'] in QUALIFIED_STACK_YIELDS:
                stack = definition.get('semantics', {}).get('stack', {})
                stackable = stack.get('value', {}).get('stackable', {}) if stack.get('state') == 'KNOWN' else {}
                if stackable.get('state') == 'KNOWN' and type(stackable.get('value')) is bool:
                    # Preserve the exact known false fact as well as true; the
                    # serialized default must not hide a qualified predecessor.
                    facts[definition['identity']['key']]['stackable'] = stackable['value']
            client = re.fullmatch(r'oteryn:item\.tibia\.i(\d+)', definition['identity']['key'])
            if client is not None and int(client.group(1)) in products:
                facts[definition['identity']['key']]['creature_product'] = True
    return facts


def corruptor_loot_projection(tables: dict, facts: dict, profiles: dict) -> list[dict]:
    """Current named drops and the corpse's source48 capacity (CORPSE48, owner 2026-11-17).

    Crystal201189f8 the_corruptor.lua:68-77 supplies chance/count fields; current
    Wiki names resolve its four stale Item IDs (QUESTPC newhaven proposal).
    Reference tables and their source48 corpse admission remain unchanged.
    """
    key = 'oteryn:loot.creature.the_corruptor'
    table = copy.deepcopy(tables[key])
    expected = {3359, 8820, 3375, 3074, 3723, 3338, 7618, 7620, 3031}
    if ({entry['item']['key'] for entry in table['entries']}
            != {f'oteryn:item.tibia.i{item}' for item in expected}
            or len(table['entries']) != len(expected)):
        raise ValueError('Corruptor source loot changed; reconcile its native projection')
    for entry in table['entries']:
        item = {7618: 266, 7620: 268, 8820: 7991}.get(
            int(entry['item']['key'].removeprefix('oteryn:item.tibia.i')))
        if item is not None:
            entry['item'] = facts[f'oteryn:item.tibia.i{item}']['item']
    # The original importer omitted unresolved source44773. Its named refined
    # bow is current51760; absent source min/max uses the established1..1 default.
    table['entries'].append({'item': facts['oteryn:item.tibia.i51760']['item'],
                             'min_count': 1, 'max_count': 1, 'probability_ppm': 47600})
    tables[key] = table
    # Include every guaranteed-vocation item and each durable decay stage, even
    # when the ordinary table cannot roll that item.
    selected = (3359, 3285, 3375, 3571, 51760, 3074, 7991, 3066, 50195, 51119, 3338,
                52113, 52114, 52115, 52116)
    for item in selected:
        fact = facts[f'oteryn:item.tibia.i{item}']
        ref = fact['item']
        exact = {'family': ref['family'], 'production_key': ref['key'],
                 'revision_ref': ref['revision']}
        rows = [row for row in profiles['records'] if row['production_definition'] == exact]
        if len(rows) != 1 or rows[0]['admission']['materializable'] is not True:
            raise ValueError(f'Corruptor requires one admitted exact native Item: {item}')
        container = rows[0]['semantics'].get('container', {})
        capacity = container.get('value', {}).get('capacity', {}) if container.get('state') == 'KNOWN' else {}
        fact['materializable'] = True
        fact['container_capacity'] = capacity['value'] if capacity.get('state') == 'KNOWN' else None
        if item in (52113, 52114, 52115) and fact['container_capacity'] != 48:
            raise ValueError('Corruptor corpse requires its source48 capacity')
        if item == 52116 and fact['container_capacity'] is not None:
            raise ValueError('Corruptor final decay stage is not a container')
    return [facts[f'oteryn:item.tibia.i{item}']['item'] for item in selected]


def known_native(field):
    return field.get('value') if isinstance(field, dict) and field.get('state') == 'KNOWN' else None


def native_item_semantics(ref: dict, profile: dict, destinations: set[str]) -> dict | None:
    """Read already-qualified exact native facts; never infer unknown physics."""
    exact = {'family': ref['family'], 'production_key': ref['key'],
             'revision_ref': ref['revision']}
    binding = profile.get('production_binding', {})
    admission = profile.get('admission', {})
    if (ref['family'] != 'Item' or profile.get('production_definition') != exact
            or binding.get('disposition') != 'EXACT' or binding.get('target') != ref
            or admission.get('materializable') is not True
            or not destinations <= set(admission.get('legal_destinations', []))):
        return None
    semantics = profile.get('semantics', {})
    physical = known_native(semantics.get('physical', {}))
    classification = known_native(semantics.get('classification', {}))
    stack = known_native(semantics.get('stack', {}))
    if not all(isinstance(value, dict) for value in (physical, classification, stack)):
        return None
    if (type(known_native(physical.get('movable', {}))) is not bool
            or type(known_native(physical.get('pickupable', {}))) is not bool
            or type(known_native(physical.get('weight', {}))) is not int
            or not 0 <= known_native(physical['weight']) <= 0xffffffff
            or classification.get('item_type', {}).get('state') not in ('KNOWN', 'NOT_APPLICABLE')
            or type(known_native(stack.get('stackable', {}))) is not bool):
        return None
    stackable = known_native(stack['stackable'])
    if admission.get('stack_class') != ('StackCapable' if stackable else 'NonStackable'):
        return None
    return semantics


def native_corpse_capacity(ref: dict, profile: dict, *, reward_boss: bool = False,
                           source_capacity: int | None = None) -> int | None:
    """Ground-container admission applies only to canonical corpse mint purposes."""
    semantics = native_item_semantics(ref, profile, {'Ground'})
    if semantics is None:
        return None
    classification = known_native(semantics['classification'])
    container = known_native(semantics.get('container', {}))
    stack = known_native(semantics['stack'])
    if (known_native(classification['item_type']) != 'CONTAINER'
            or known_native(stack['stackable']) is not False or not isinstance(container, dict)):
        return None
    capacity = known_native(container.get('capacity', {}))
    # Physical capacity and the 48-entry MINT work bound (CORPSE48) are distinct.
    # Crystal201189f items.xml declares48 for these exact Soul War corpses.
    # Ground-only physical capacity does not raise the 48-item MINT work bound.
    source_48 = {f'oteryn:item.tibia.i{i}' for i in (
        33797,33801,33805,33809,33813,33817,33859,33863,33867,33871,33875,33889,
        33897,33901,33905,33909)}
    if (type(capacity) is int and capacity == 48 and ref['key'] in source_48
            and profile['admission']['legal_destinations'] == ['Ground']):
        return capacity
    # Exact QuestPC7 source physical capacities are independent of the 48-entry
    # corpse MINT/work/view limits (CORPSE48). No general container policy changes.
    questpc7_capacity = {'oteryn:item.tibia.i6048': 36,
                        'oteryn:item.tibia.i20972': 38,
                        'oteryn:item.tibia.i33821': 48}
    physical = known_native(semantics['physical'])
    if (type(capacity) is int and capacity == questpc7_capacity.get(ref['key'])
            and profile['admission']['legal_destinations'] == ['Ground']
            and known_native(physical['weight']) == 0
            and known_native(physical['movable']) is False
            and known_native(physical['pickupable']) is False):
        return capacity
    # Reward-boss loot stays in personal entitlements; the physical corpse retains
    # its source capacity. Ordinary corpse contents keep GAMEITEM01's 48-entry cap
    # (CORPSE48, owner 2026-11-17), matching CreatureRewardTable's per-creature admission rule.
    if (source_capacity is not None and capacity == source_capacity
            and profile['admission']['legal_destinations'] == ['Ground']):
        return capacity
    maximum = 0xffffffff if reward_boss else 48
    return capacity if type(capacity) is int and 1 <= capacity <= maximum else None


def native_loot_stack_facts(profile: dict) -> dict:
    stack_class = profile['admission'].get('stack_class')
    if stack_class not in ('StackCapable', 'NonStackable'):
        return {}
    stackable = stack_class == 'StackCapable'
    result = {'stackable': stackable}
    stack = known_native(profile.get('semantics', {}).get('stack', {})) or {}
    maximum = known_native(stack.get('stack_max', {}))
    if stackable and maximum is not None and maximum != 100:
        result['stack_maximum'] = maximum
    return result


def native_loot_yield_facts(ref: dict, profile: dict) -> dict | None:
    """Normal yields additionally require admitted carried custody and pickup physics."""
    semantics = native_item_semantics(ref, profile, {'Ground', 'CharacterInventory'})
    if semantics is None:
        return None
    physical = known_native(semantics['physical'])
    if (known_native(physical['movable']) is not True
            or known_native(physical['pickupable']) is not True):
        return None
    container = semantics.get('container', {})
    capacity = None
    if container.get('state') == 'KNOWN':
        capacity = known_native(container.get('value', {}).get('capacity', {}))
        if type(capacity) is not int or not 0 < capacity <= 0xffffffff:
            return None
    elif container.get('state') != 'NOT_APPLICABLE':
        return None
    charges = semantics.get('charges', {})
    count = None
    if charges.get('state') == 'KNOWN':
        count = known_native(charges.get('value', {}).get('count', {}))
        if type(count) is not int or not 0 <= count <= 0xffffffff:
            return None
    elif charges.get('state') != 'NOT_APPLICABLE':
        return None
    fact = {'item': ref, 'materializable': True, 'container_capacity': capacity,
            **native_loot_stack_facts(profile)}
    if count:
        fact['charges'] = count
    return fact


def loot_item_profiles(profile_raw: bytes, updates_raw: bytes | None = None) -> dict:
    """Resolve the same Item record revisions that the manifest loader uses."""
    document = json.loads(profile_raw)
    if updates_raw is None:
        return document
    updates = json.loads(updates_raw)
    if updates.get('base_sha256') != digest(profile_raw):
        raise ValueError('Loot Item updates do not match the native Item provider')
    by_key = {row['production_definition']['production_key']: row for row in document['records']}
    by_key.update((row['production_definition']['production_key'], row) for row in updates['records'])
    document['records'] = list(by_key.values())
    return document


def loot_tables(creatures: dict, creature_definitions: Path = CREATURE_DEFINITIONS,
                loot_definitions: Path = LOOT_DEFINITIONS, item_definitions: Path = ITEM_DEFINITIONS,
                native_item_profiles: dict | None = None, *,
                qualify_carried_yields: bool | None = None,
                canonical_root: Path | None = None) -> bytes:
    """The `loot_tables` section (OTERYN_NATIVE_LOOT_TABLES/v1, OTNGP08): one `creature_loot` row per
    pinned Creature profile with its definition's `loot` reference copied as is (`null` for a
    profile with no Creature definition), exactly the referenced loot tables, and the admission
    facts of every Item those tables, pinned corpses and Forge creature resource name. A named Item missing from the
    Item definitions refuses the section."""
    definitions = {}
    for path in sorted(creature_definitions.glob('creatures-*.json')):
        _, shard = read(path)
        for record in shard['records']:
            definitions[record['definition']['identity']['key']] = record['definition']
    tables = {}
    for path in sorted(loot_definitions.glob('loot-*.json')):
        _, shard = read(path)
        for record in shard['records']:
            definition = record['definition']
            if definition['identity']['key'] in tables:
                raise ValueError(f"Loot table given twice: {definition['identity']['key']}")
            tables[definition['identity']['key']] = definition
    facts = item_facts(item_definitions)
    quest_yields = set()
    slice_creatures = set()
    cloot3_creatures = set()
    source_capacities = {}
    source_private_corpses = {}
    # Repository-authored Quest rules bind the complete canonical dataset.
    canonical_inputs = canonical_root is not None or (
        creature_definitions.resolve() == CREATURE_DEFINITIONS.resolve()
        and loot_definitions.resolve() == LOOT_DEFINITIONS.resolve()
        and item_definitions.resolve() == ITEM_DEFINITIONS.resolve()
    )
    source_root = canonical_root or ROOT
    native_only_corpses = set()
    if canonical_inputs:
        migration_tools = str(source_root / 'tools/content-migration')
        if migration_tools not in sys.path:
            sys.path.insert(0, migration_tools)
        import ordinary_corpse_cohort
        cohort = ordinary_corpse_cohort.packet(source_root)
        source_capacities = {ordinary_corpse_cohort.PREFIX + str(number):
                             cohort['items'][str(number)]['capacity']
                             for number in cohort['large'].values()}
        source_private_corpses = {
            ordinary_corpse_cohort.CREATURE_PREFIX + creature:
            (ordinary_corpse_cohort.item_ref(number), cohort['items'][str(number)]['capacity'])
            for creature, number in cohort['private_admissions'].items()
        }
        import quest_corpse_profiles
        import w4_content
        w4 = w4_content.read(source_root)
        for creature in w4_content.ROOTTHINGS:
            ref = w4_content.item(w4["corpses"][creature])
            if ref["key"] not in facts:
                facts[ref["key"]] = {
                    "item": ref, "materializable": False, "container_capacity": None,
                }
                native_only_corpses.add(ref["key"])
        quest_corpse_profiles.apply_loot_facts(facts, source_root, creatures)
        import protected_loot_yields
        quest_yields = protected_loot_yields.ITEMS
        import quest_loot_profiles

        import loot_slice_one
        slice_creatures = loot_slice_one.creatures(source_root)
        loot_slice_one.project_tables(definitions, tables, facts)
        # The Halloween boss's personal stacks are distinct from the knife reward.
        _, pumpkin = read(loot_definitions / 'the-mutated-pumpkin.json')
        for stack in pumpkin['entries']:
            entry, = [row for row in tables[pumpkin['table']]['entries']
                      if row['item']['key'] == stack['item']]
            if entry['probability_ppm'] != 1_000_000 or stack['count'] <= 0:
                raise ValueError(f"Invalid Mutated Pumpkin stack: {stack['item']}")
            entry['min_count'] = entry['max_count'] = stack['count']
        # Crystal 201189f8 data-global/monster/humans/*_of_the_cult.lua
        # binds the four Hunter verses to the cultist ranks in order.
        for rank, source_id, ppm in (
            ('novice', 6087, 9700),
            ('acolyte', 6088, 4800),
            ('adept', 6089, 7000),
            ('enlightened', 6090, 4900),
        ):
            key = f"oteryn:loot.creature.{rank}_of_the_cult"
            entries = [
                entry
                for entry in tables[key]["entries"]
                if entry["item"]["key"] == f"oteryn:item.tibia.i{source_id}"
            ]
            if len(entries) != 1 or (
                entries[0]["min_count"],
                entries[0]["max_count"],
            ) != (1, 1):
                raise ValueError(f"Hunter music sheet source binding differs: {key}")
            entries[0]["probability_ppm"] = ppm
        quest_loot_profiles.apply_loot_facts(
            facts, source_root, creatures, tables, native_item_profiles
        )
        import nrwicked_profiles
        nrwicked_profiles.bind_hard_loot(source_root, creatures, definitions, tables)
        import cloot3_item_profiles
        cloot3_creatures = cloot3_item_profiles.creatures(source_root)
        # The retained WorldObject i51302 has no corresponding drop in these
        # exact Crystal Lua tables or their TibiaWiki loot lists.
        for creature in ('ratmiral_blackwhiskers', 'tentugly_s_head', 'the_dread_maiden'):
            key = f'oteryn:loot.creature.{creature}'
            table = tables[key]
            invalid = cloot3_item_profiles.item_ref(cloot3_item_profiles.INVALID_WORLD_REF)
            table['entries'] = [entry for entry in table['entries'] if entry['item'] != invalid]
        # Crystal names the ice cube in Thawing Dragon Lord and resolves the
        # same ambiguous name to portable i7441 in Moonsnow Magnolia. Tibia
        # confirms i7441 for the Thawing Dragon Lord drop.
        thawing = tables['oteryn:loot.creature.thawing_dragon_lord']
        for entry in thawing['entries']:
            if entry['item'] == cloot3_item_profiles.item_ref(cloot3_item_profiles.ICE_CUBE_VISUAL):
                entry['item'] = cloot3_item_profiles.item_ref(cloot3_item_profiles.PORTABLE_ICE_CUBE)
    bindings, named, used = {}, {}, {}
    corpse_refs, yield_keys, corpse_tables = {}, set(), {}
    reward_boss_corpses = set()
    # Calls supplying a candidate provider may be building intermediate content.
    # The final composition explicitly qualifies the same closure as a disk read.
    if qualify_carried_yields is None:
        qualify_carried_yields = native_item_profiles is None
    source_private_capacities = {}
    profile_path = item_definitions / 'spell-native-profiles.json'
    if native_item_profiles is None:
        updates = profile_path.with_name('srx1-item-updates.json')
        profile_raw = profile_path.read_bytes() if profile_path.exists() else None
        # Intermediate Cake composition runs before the SRX-1 supplement is rebuilt.
        native_profiles = (loot_item_profiles(profile_raw,
                                              updates.read_bytes() if qualify_carried_yields and updates.exists() else None)
                           if profile_raw is not None else {'records': []})
        starter_path = item_definitions / 'starting-loadout-profiles.json'
        if slice_creatures and starter_path.exists():
            _, starter_profiles = read(starter_path)
            native_profiles['records'].extend(starter_profiles['records'])
    else:
        native_profiles = native_item_profiles
    native_by_key = {}
    for profile in native_profiles['records']:
        native_by_key.setdefault(profile['production_definition']['production_key'], []).append(profile)

    def name(ref):
        fact = facts.get(ref['key'])
        if ref['family'] != 'Item' or fact is None or fact['item'] != ref:
            raise ValueError(f"Item named by the loot section is not an exact Item definition: {ref['key']}")
        named[ref['key']] = fact

    if canonical_inputs and qualify_carried_yields:
        import cloot2_item_admissions
        cloot2_item_admissions.apply_loot_facts(source_root, tables, facts, native_by_key)

    if any(record['profile']['target']['key'] == 'oteryn:creature.the_corruptor'
           for record in creatures['records']):
        for ref in corruptor_loot_projection(tables, facts, native_profiles):
            name(ref)

    from isle_of_evil_item_profiles import CORPSES as isle_corpses

    isle_no_loot = set()
    for record in creatures['records']:
        target = record['profile']['target']
        if target['key'] in bindings:
            raise ValueError(f"Creature profile given twice: {target['key']}")
        definition = definitions.get(target['key'])
        loot = None
        if definition is not None:
            if definition['identity'] != target:
                raise ValueError(f"Creature profile differs from its definition: {target['key']}")
            corpse = record['profile']['data']['profile']['details'].get('corpse_item')
            private = record['profile']['data']['profile']['details'].get('system_eligibility', {}).get('reward_boss') is True
            if source_private := source_private_corpses.get(target['key']):
                if not private or corpse != source_private[0]:
                    raise ValueError(f"Private Creature source corpse changed: {target['key']}")
                source_private_capacities[corpse['key']] = source_private[1]
            if corpse is not None:
                name(corpse)
                corpse_refs[corpse['key']] = corpse
                if private:
                    reward_boss_corpses.add(corpse['key'])
            loot = definition['loot']
            isle_body = isle_corpses.get(target['key'].removeprefix('oteryn:creature.'))
            if isle_body is not None and corpse and corpse['key'] == f'oteryn:item.tibia.i{isle_body}':
                # Crystal's six Isle bosses have no regular loot entries.
                loot = None
                isle_no_loot.add(target['key'])
            if loot is not None:
                table = tables.get(loot['key'])
                if table is None or table['identity'] != loot:
                    raise ValueError(f"Creature loot reference has no exact loot table: {loot['key']}")
                used[loot['key']] = table
                if corpse is not None:
                    corpse_tables.setdefault(loot['key'], set()).add(corpse['key'])
                def name_entries(entries):
                    for entry in entries:
                        if entry['item']['key'] in native_only_corpses:
                            raise ValueError(f"Native-only corpse cannot be a loot yield: {entry['item']['key']}")
                        name(entry['item'])
                        yield_keys.add(entry['item']['key'])
                        name_entries(entry.get('children', []))
                name_entries(table['entries'])
        bindings[target['key']] = {'creature': target, 'loot': loot}
    # Only canonical current CreatureProfile corpse references receive stronger native
    # Ground admission. A reference also used as an ordinary loot yield retains its
    # original static facts, so this producer cannot widen general yield admission.
    qualified_corpses = set()
    for key, ref in corpse_refs.items():
        profiles = native_by_key.get(key, [])
        if key in yield_keys or len(profiles) != 1:
            continue
        capacity = native_corpse_capacity(ref, profiles[0], reward_boss=key in reward_boss_corpses,
                                         source_capacity=source_capacities.get(key))
        if capacity is not None:
            facts[key]['materializable'] = True
            facts[key]['container_capacity'] = capacity
            if capacity == source_private_capacities.get(key):
                # An exact private-reward body also serves an existing ordinary quest rule.
                facts[key].pop('ordinary_corpse_only', None)
            if not facts[key].get('ordinary_corpse_only'):
                qualified_corpses.add(key)
    # These exact quest yields already have admitted native pickup and carried
    # profiles. Keep source tables and rates as authored.
    quest_yields = quest_yields | {f'oteryn:item.tibia.i{i}' for i in (
        3235, 3236, 3237, 3238, 3239, 3240, 3241, 3244, 3348, 3403, 5893, 5899, 5925,
        6087, 6088, 6089, 6090,
    )}
    for key in sorted(quest_yields & yield_keys):
        if not facts[key]['materializable']:
            profiles = native_by_key.get(key, [])
            native = native_loot_yield_facts(facts[key]['item'], profiles[0]) if len(profiles) == 1 else None
            if native is not None:
                facts[key].update(native)
    # Complete the selected portable loot and source-qualified corpse closures.
    # A loot yield requires carried and Ground custody plus pickup physics.
    def admit_yields(entries):
        for entry in entries:
            key = entry['item']['key']
            fact = facts[key]
            profiles = native_by_key.get(key, [])
            needs_stack_policy = fact.get('creature_product') and 'stackable' not in fact
            if len(profiles) == 1 and (not fact['materializable'] or needs_stack_policy):
                native = native_loot_yield_facts(entry['item'], profiles[0])
                if native is not None:
                    if not fact['materializable']:
                        fact.update(native)
                    # Existing creature products may already be materializable
                    # without publishing their exact native stack policy.
                    fact.setdefault('stackable', native['stackable'])
            admit_yields(entry.get('children', []))
    for creature in sorted((slice_creatures & bindings.keys()) - isle_no_loot):
        reference = bindings[creature]['loot']
        if reference is None:
            raise ValueError(f'Selected creature has no loot binding: {creature}')
        admit_yields(used[reference['key']]['entries'])
    for key, corpses in corpse_tables.items():
        if corpses & qualified_corpses:
            admit_yields(used[key]['entries'])
    for creature in sorted(cloot3_creatures):
        binding = bindings.get(creature)
        if binding is not None and binding['loot'] is not None:
            admit_yields(used[binding['loot']['key']]['entries'])
    # Every table reads the same exact carried Item stack policy, including
    # yields that were materializable before any of the slice admissions.
    for key in yield_keys:
        fact = facts[key]
        profiles = native_by_key.get(key, [])
        if not fact['materializable'] or len(profiles) != 1:
            continue
        profile = profiles[0]
        ref = fact['item']
        exact = {'family': ref['family'], 'production_key': ref['key'],
                 'revision_ref': ref['revision']}
        admission = profile['admission']
        if (profile['production_definition'] == exact
                and admission['materializable'] is True
                and 'CharacterInventory' in admission['legal_destinations']):
            stack = native_loot_stack_facts(profile)
            if stack and (stack['stackable'] or 'stackable' in fact):
                fact.update(stack)
    # FORGECREATURE: this resource is added by the live fiend's death classification,
    # rather than by every creature's static loot table. Preserve core admission facts.
    sliver = facts.get('oteryn:item.tibia.i37109')
    if sliver is not None:
        # FORGECREATURE admits this resource through its native Item profile;
        # the legacy definition deliberately remains reference-only.
        profiles = native_profiles
        ref = sliver['item']
        exact = {'family': ref['family'], 'production_key': ref['key'],
                 'revision_ref': ref['revision']}
        admitted = [row for row in profiles['records']
                    if row['production_definition'] == exact]
        if len(admitted) != 1:
            raise ValueError('Forge resource requires one exact native Item profile')
        sliver['materializable'] = admitted[0]['admission']['materializable'] is True
        sliver.update(native_loot_stack_facts(admitted[0]))
        name(sliver['item'])
    if max(len(bindings), len(used), len(named)) > LOOT_RECORDS_MAX:
        raise ValueError('Loot section exceeds its record bound')
    order = lambda rows: [rows[key] for key in sorted(rows, key=lambda key: key.encode('utf-8'))]
    line = lambda value: json.dumps(value, ensure_ascii=False, separators=(',', ':'), sort_keys=True)
    lists = {'creature_loot': order(bindings),
             'tables': [{key: table[key] for key in ('identity', 'algorithm', 'entries')} for table in order(used)],
             'items': order(named)}
    body = ',\n'.join(f'"{key}":[\n' + ',\n'.join(line(row) for row in rows) + '\n]' for key, rows in lists.items())
    raw = ('{"schema":"OTERYN_NATIVE_LOOT_TABLES/v1",\n' + body + '}\n').encode('utf-8')
    if canonical_inputs and native_item_profiles is None and qualify_carried_yields:
        from register_spell_families import NATIVE_MANIFEST, refine_loot_inputs

        loot_path = LOOT_TABLES.relative_to(source_root).as_posix()
        generated = {
            loot_path: raw,
            profile_path.resolve().relative_to(source_root).as_posix(): profile_raw,
            NATIVE_MANIFEST: (source_root / NATIVE_MANIFEST).read_bytes(),
        }
        refine_loot_inputs(source_root, generated)
        return generated[loot_path]
    return raw


def refresh_loot_tables(output: Path = LOOT_TABLES) -> str:
    """Write the registered loot section using the current production providers."""
    migration_tools = str(ROOT / 'tools/content-migration')
    if migration_tools not in sys.path:
        sys.path.insert(0, migration_tools)
    import register_spell_families as registered
    from srx1_profile_updates import PATH as item_updates
    from starting_loadout_profiles import FRAGMENT

    providers = registered.spell_import.PROVIDER_DESTINATIONS
    inputs = (providers['item_profiles'], providers['creature_profiles'],
              registered.NATIVE_MANIFEST, FRAGMENT)
    generated = {path: (ROOT / path).read_bytes() for path in inputs}
    if (ROOT / item_updates).is_file():
        generated[item_updates] = (ROOT / item_updates).read_bytes()
    registered.refresh_registered_loot(ROOT, generated)
    raw = generated[LOOT_TABLES.relative_to(ROOT).as_posix()]
    if len(raw) > LIMITS['loot_tables']:
        raise ValueError('Native input exceeds bounded provider size: loot_tables')
    output.write_bytes(raw)
    return digest(raw)


def build(args) -> dict:
    output = args.out
    output.mkdir(parents=True, exist_ok=True)
    catalog_raw, catalog = read(args.catalog)
    selection_raw, selection = read(args.selection)
    census_count = len(catalog['bundles']) + len(catalog.get('removed', []))
    if census_count != args.expected_spells:
        raise ValueError(f'Expected {args.expected_spells} census identities, found {census_count}')
    if selection['catalog_sha256'] != digest(catalog_raw) or selection['revision'] != catalog['revision']:
        raise ValueError('Executable catalogue/source selection mismatch')
    for row in selection['selections']:
        for source in row['source_proofs']:
            expected = {'opentibiabr/canary': CANARY, 'zimbadev/crystalserver': CRYSTAL}.get(source['repository'])
            if expected and source['revision'] != expected:
                raise ValueError('Current source selection revision mismatch')
    if not re.fullmatch(r'[A-Za-z0-9:._/-]+', args.build_revision):
        raise ValueError('Explicit Character build content revision required')
    creatures, presentations, familiar_proof = merged_profiles(args.familiars)
    skeleton = getattr(args, 'skeleton', None)
    skeleton_proof = merge_skeleton(creatures, presentations, skeleton) if skeleton else None
    population = getattr(args, 'population', None)
    population_proof = merge_companion_population(creatures, presentations, population) if population else None
    closure = dependency_report(creatures, presentations, args.familiars, familiar_proof, skeleton, population)
    if population:
        _, dep = read(population/'companion-population-dependency-profiles.json')
        closure['source_only_record_dependencies_without_authoring_profiles'] = dep['record_only_dependencies']
        closure['unsupported_companion_source_profiles'] = population_proof['unsupported_source_profiles']
    missing_companions = getattr(args, 'missing_companions', None)
    missing_proof = qualify_missing_companion_audit(missing_companions) if missing_companions else None
    if missing_proof:
        closure['reconverted_source_only_ineligible_companions'] = missing_proof['bundles']
        for name in (*missing_proof['outputs'], 'missing-companion-source-proof.json'):
            (output/name).write_bytes((missing_companions/name).read_bytes())
    payloads = {'catalog': catalog_raw, 'source_selection': selection_raw,
                'creature_profiles': encoded(creatures), 'presentation_profiles': encoded(presentations)}
    providers = {'item_profiles': args.items, 'spell_appearances': args.appearances,
                 'build_training': args.training, 'familiar_config': args.familiar_config,
                 'familiar_defenses': args.familiar_defenses, 'wheel_profile': args.wheel,
                 'source_world': args.source_world,
                 'progression': getattr(args, 'progression', None)}
    for key, path in providers.items():
        if path:
            raw, _ = read(path)
            payloads[key] = raw
    if 'progression' in payloads:
        payloads['item_keys'] = item_keys()  # OTNGP07: the Item key set rides only with progression
        payloads['loot_tables'] = loot_tables(creatures)  # OTNGP08: the loot section rides with the key set
    appearance_source = getattr(args, 'appearance_source', None)
    if appearance_source:
        import build_spell_appearances
        payloads['spell_appearances'] = encoded(build_spell_appearances.build(appearance_source, creatures,
            population_proof['appearance_source_paths'] if population_proof else None))
    closure['executable_appearance_closure'] = qualify_appearance_closure(
        creatures, presentations, json.loads(payloads['spell_appearances']))
    if len(payloads['item_profiles']) > LIMITS['item_profiles']:
        raise ValueError('Native input exceeds bounded provider size: item_profiles')
    items = json.loads(payloads['item_profiles'])
    require_item_record_bound(items)
    item_closure = qualify_item_closure(catalog, items)
    closure['executable_item_closure'] = item_closure
    if not items['records']:
        raise ValueError('Full input requires actual nonempty Item policies')
    item_source_proof = None
    if getattr(args, 'item_proof', None):
        item_proof_raw, item_proof = read(args.item_proof)
        if item_proof['output_sha256'] != digest(payloads['item_profiles']):
            raise ValueError('Item provider/source proof hash mismatch')
        # Retain derivation hashes and qualification facts without raw XML excerpts.
        item_source_proof = {key: value for key, value in item_proof.items()
                             if key != 'source_rows'}
        item_source_proof['complete_source_proof_sha256'] = digest(item_proof_raw)
        (output / 'item-source-proof.json').write_bytes(encoded(item_source_proof))
    manifest = {'schema': 'OTERYN_NATIVE_GAMEPLAY_MANIFEST/v5',
                'native_map_profile': args.native_map_profile}
    for key, raw in payloads.items():
        if len(raw) > LIMITS[key]:
            raise ValueError(f'Native input exceeds bounded provider size: {key}')
        filename = key.replace('_', '-') + '.json'
        (output / filename).write_bytes(raw)
        manifest[key] = {'path': filename, 'sha256': digest(raw)}
    manifest['build_training']['content_revision'] = args.build_revision
    (output / 'manifest.json').write_bytes(encoded(manifest))
    for name in ('familiar-dependency-profiles.json', 'familiar-profile-source-proof.json'):
        (output / name).write_bytes((args.familiars / name).read_bytes())
    if skeleton:
        for name in ('skeleton-dependency-profiles.json', 'skeleton-profile-source-proof.json'):
            (output/name).write_bytes((skeleton/name).read_bytes())
    if population:
        for name in ('companion-population-dependency-profiles.json', 'companion-population-source-proof.json',
                     'companion-population-source-only-profiles.json'):
            (output/name).write_bytes((population/name).read_bytes())
    (output / 'source-closure-report.json').write_bytes(encoded(closure))
    evidence = {'schema': 'OTERYN_FULL_SPELL_NATIVE_INPUT_PROOF/v1',
                'classification': 'Explicit local candidate; OTS source hypotheses only',
                'current_sources': {'canary': CANARY, 'crystal': CRYSTAL},
                'familiar_definition_revision': FORMAL,
                'spell_identity_count': census_count,
                'executable_spell_count': len(catalog['bundles']),
                'excluded_spell_count': len(catalog.get('removed', [])), 'creature_count': len(creatures['records']),
                'skeleton_source_proof_sha256':digest(encoded(skeleton_proof)) if skeleton_proof else None,
                'missing_companion_source_proof_sha256':digest(encoded(missing_proof)) if missing_proof else None,
                'companion_population_source_proof_sha256':digest(encoded(population_proof)) if population_proof else None,
                'item_policy_count': len(items['records']),
                'character_build_content_revision': args.build_revision,
                'manifest_sha256': digest(encoded(manifest)),
                'item_source_proof_sha256': digest(encoded(item_source_proof)) if item_source_proof else None,
                'appearance_generation': {
                    'mode': 'Complete pinned-source generation' if appearance_source else 'Caller-provided exact bytes',
                    'producer_sha256': digest((NATIVE/'build_spell_appearances.py').read_bytes()) if appearance_source else None,
                    'source_revision': CANARY if appearance_source else None,
                    'additional_exact_source_revisions': [CRYSTAL] if population_proof and population_proof.get('unchanged_foreign_definitions') else []},
                'producer_sources': [
                    {'path': str(path), 'sha256': digest(path.read_bytes())}
                    for path in [NATIVE / 'creature_profiles.json', NATIVE / 'presentation_profiles.json',
                                 NATIVE / 'profile-sources.json',
                                 args.familiars / 'familiar-creature-profiles.json',
                                 args.familiars / 'familiar-presentation-profiles.json',
                                 args.familiars / 'familiar-dependency-profiles.json',
                                 args.familiars / 'familiar-profile-source-proof.json',
                                 Path(__file__) ]],
                'inputs': manifest, 'source_closure_report_sha256': digest(encoded(closure)),
                'runtime_activation': 'Not performed; independent Content issuance remains required',
                'raw_asset_redistribution': False}
    (output / 'input-proof.json').write_bytes(encoded(evidence))
    return evidence


def main():
    if sys.argv[1:] == ['--refresh-item-keys']:
        print(json.dumps({'item_keys_sha256': refresh_item_keys()}))
        return
    if sys.argv[1:] == ['--refresh-loot-tables']:
        print(json.dumps({'loot_tables_sha256': refresh_loot_tables()}))
        return
    parser = argparse.ArgumentParser(description=__doc__,
                                     epilog='--refresh-item-keys alone regenerates item-keys.json; '
                                            '--refresh-loot-tables alone regenerates loot-tables.json')
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--catalog', type=Path, default=SAMPLES / 'executable-spell-catalog.json')
    parser.add_argument('--selection', type=Path, default=SAMPLES / 'executable-spell-source-selection.json')
    parser.add_argument('--expected-spells', type=int, default=252)
    parser.add_argument('--familiars', type=Path, default=Path('/workspace/spells-r21-implemented/familiar-profiles'))
    parser.add_argument('--skeleton', type=Path, default=Path('/workspace/spells-r21-implemented/skeleton-profiles'))
    parser.add_argument('--items', type=Path, required=True)
    parser.add_argument('--item-proof', type=Path)
    parser.add_argument('--build-revision', required=True)
    parser.add_argument('--appearances', type=Path, default=NATIVE / 'spell_appearances.json')
    parser.add_argument('--missing-companions', type=Path, default=Path('/workspace/spells-r21-implemented/missing-companion-profiles'))
    parser.add_argument('--population', type=Path, default=Path('/workspace/spells-r21-implemented/companion-population-profiles'))
    parser.add_argument('--appearance-source', type=Path, default=Path('/workspace/spell-sources/canary'),
                        help='Generate the complete exact Creature appearance closure from pinned source blobs')
    parser.add_argument('--training', type=Path, default=NATIVE / 'build-training.json')
    parser.add_argument('--familiar-config', type=Path, default=NATIVE / 'familiar-config.json')
    parser.add_argument('--familiar-defenses', type=Path, default=NATIVE / 'familiar-defenses.json')
    parser.add_argument('--wheel', type=Path, default=NATIVE / 'wheel-profile.json')
    parser.add_argument('--source-world', type=Path)
    parser.add_argument('--progression', type=Path,
                        help='canonical progression section (build_progression.py --section-out); selects OTNGP06')
    parser.add_argument('--native-map-profile', choices=('accepted-entry-r1', 'source-qualified-spell-entry-r2'), default='accepted-entry-r1')
    args = parser.parse_args()
    if args.source_world and args.native_map_profile != 'accepted-entry-r1':
        parser.error('source-world requires accepted-entry-r1 as the native inner map profile')
    evidence = build(args)
    print(json.dumps({key: evidence[key] for key in ('spell_identity_count', 'creature_count', 'item_policy_count', 'manifest_sha256')}))


if __name__ == '__main__':
    main()

"""Canonical D277 source facts plus independently checked native projections.

Historical variant dispositions remain intact. Only a complete, pinned
`native_contents` projection is admitted by the existing W15b claim owner.
"""
import copy
import hashlib
import json
from pathlib import Path

import container_native
import charge_native
import global_corrections
import poison_daggers
import itemhold_charge_precedence
import reward_claim_variant_migration as migration

PROFILE = 'authored_variant_v1'
SCHEMA = 'OTERYN_REWARD_CLAIM_VARIANT_SHARD/v1'
# Refreshed only by tools/content-migration/refresh_reward_stack_weight_proof.py.
STACK_NORMALIZATION_PROOF_SHA256 = '537bdfe26f2b3b3e6bb608bb7ddbcb5cac9a14252e16695e3e3e2c86d0cbfb1e'


def canonical_schema(root):
    """Reuse covered reward vocabulary; this profile cannot admit native execution."""
    vocabulary = migration.read(root, migration.SOURCE_SCHEMA)
    defs = copy.deepcopy(vocabulary['$defs'])
    props = {'identity': {'$ref': '#/$defs/identity'}, 'claim': defs['claim']['properties']['claim'],
        'provenance': {'type': 'object', 'additionalProperties': False,
            'required': ['pilot_key', 'pilot_revision'], 'properties': {
                'pilot_key': {'type': 'string'}, 'pilot_revision': {'type': 'string'},
                'wiki': {'const': poison_daggers.WIKI},
                'premium_source': {'type': 'string', 'minLength': 1}}},
        'definition_profile': {'const': PROFILE},
        'readiness': {'enum': ['waiting_implementation', 'waiting_data']},
        'native_admission': {'const': 'WAITING_IMPLEMENTATION'},
        'quest': {'$ref': '#/$defs/ref'}, 'placements': {'type': 'array', 'minItems': 1,
            'items': {'type': 'object', 'additionalProperties': False,
                'required': ['appearance_tibia_id', 'source_binding', 'reward'], 'properties': {
                    'appearance_tibia_id': {'type': 'integer', 'minimum': 1},
                    'quest_transition': {'type': 'string', 'pattern': '^oteryn:quest-transition/'},
                    'source_binding': {'type': 'object', 'additionalProperties': False,
                        'required': ['project_position', 'legacy_unique_ids'], 'properties': {
                            'project_position': {'$ref': '#/$defs/position'},
                            'legacy_unique_ids': {'type': 'array', 'minItems': 1, 'uniqueItems': True,
                                'items': {'type': 'object', 'additionalProperties': False,
                                    'required': ['server', 'unique_id'], 'properties': {
                                        'server': {'enum': ['canary', 'crystalserver']},
                                        'unique_id': {'type': 'integer', 'minimum': 1}}}}}},
                    'reward': {'$ref': '#/$defs/reward'},
                    'achievement_grant': {'$ref': 'oteryn:schema/reward-claim-source-migration-packet/v1#/properties/records/items/properties/achievement_grants/items/properties/grant_request'}}}},
        'data_holds': {'type': 'array', 'items': {'type': 'object'}},
        'source_variant': {'$ref': 'oteryn:schema/reward-claim-source-migration-packet/v1#/properties/records/items'}}
    props['claim']['properties']['requires_premium'] = {'type': 'boolean'}
    props['native_contents'] = {
        'type': 'object', 'additionalProperties': False,
        'required': ['schema', 'revision', 'source_sha256', 'placements'],
        'properties': {
            'schema': {'const': 'OTERYN_NATIVE_CONTAINER_REWARD/v1'},
            'revision': {'const': container_native.REVISION},
            'source_sha256': {'const': container_native.SOURCE_SHA256},
            'source_difference': {'enum': [container_native.MEDUSA_DIFFERENCE,
                'WIKI_MILK_OVERRIDES_DONOR_WATER', 'WIKI_WINE_OVERRIDES_DONOR_WATER',
                'CRYSTAL_PRESENT_WATER_SUBTYPES', 'EXACT_SOURCE_CHARGES_NOT_DEFINITION_DEFAULTS']},
            'placements': {'type': 'array', 'minItems': 1, 'items': {
                'type': 'object', 'additionalProperties': False,
                'required': ['unique_id', 'line', 'root', 'capacity', 'contents', 'completion'],
                'properties': {
                    'unique_id': {'type': 'integer', 'minimum': 1, 'maximum': 65535},
                    'line': {'type': 'integer', 'minimum': 1},
                    'root': {'$ref': '#/$defs/ref'},
                    'capacity': {'type': ['integer', 'null'], 'minimum': 1, 'maximum': 65535},
                    'achievement': {'$ref': '#/$defs/ref'},
                    'root_text': {'type': 'string', 'minLength': 1, 'maxLength': 4000},
                    'root_charges_remaining': {'const': 1},
                    'completion': {'type': 'object', 'additionalProperties': False,
                        'required': ['kind', 'key'], 'properties': {
                            'kind': {'enum': ['storage', 'quest_kv']}, 'key': {'type': 'string', 'minLength': 1}}},
                    'contents': {'type': 'array', 'minItems': 0, 'maxItems': 20, 'items': {
                        'type': 'object', 'additionalProperties': False, 'required': ['item', 'count'],
                        'properties': {'item': {'$ref': '#/$defs/ref'},
                            'count': {'type': 'integer', 'minimum': 1, 'maximum': 100},
                            'key_number': {'type': 'integer', 'minimum': 1, 'maximum': 65535},
                            'fluid_subtype': {'type': 'integer', 'minimum': 1, 'maximum': 255},
                            'charges_remaining': {'const': 1},
                            'text': {'type': 'string', 'minLength': 1, 'maxLength': 4000}}}}
                }}}
        }}
    return {'$schema': vocabulary['$schema'], '$id': 'oteryn:schema/canonical-reward-claim-variant/v1',
        '$defs': defs, 'type': 'object', 'additionalProperties': False,
        'required': sorted(set(props) - {'quest', 'native_contents'}), 'properties': props}



def serialized_item_stacks(reward, items, stack_problem):
    """Serialize authored totals into known admitted stacks; never change random odds.

    Original raw arguments and donor execution remain in source_variant. This
    DATA representation alone does not admit a native reward. The separately
    proved native_contents projection controls container execution.
    """
    serialized = []
    for quantity in reward.get('items', []):
        item = items[quantity['item']['key']]
        stack = item.get('semantics', {}).get('stack', {})
        maximum = stack.get('value', {}).get('stack_max', {}) if stack.get('state') == 'KNOWN' else {}
        limit = maximum.get('value') if maximum.get('state') == 'KNOWN' else None
        if (item.get('stack_class') == 'StackCapable' and type(limit) is int
                and 1 <= limit <= 100 and stack_problem(item, limit) is None):
            count = quantity['count']
            while count > limit:
                serialized.append({'item': copy.deepcopy(quantity['item']), 'count': limit})
                count -= limit
            serialized.append({'item': copy.deepcopy(quantity['item']), 'count': count})
        else:
            serialized.append(copy.deepcopy(quantity))
    reward['items'] = serialized



def semantic_digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(',', ':')).encode()).hexdigest()


def stack_normalization_proof():
    path = Path(__file__).with_name('reward_stack_normalization.json')
    if hashlib.sha256(path.read_bytes()).hexdigest() != STACK_NORMALIZATION_PROOF_SHA256:
        raise ValueError('selected stack normalization proof changed')
    return json.loads(path.read_text())


def stack_normalization_checks():
    proof = stack_normalization_proof()
    return [{'code': 'OTERYN_SELECTED_STACK_SERIALIZATION', 'proof_path':
        'tools/content-schema/reward-claim-authoring/reward_stack_normalization.json',
        'proof_sha256': STACK_NORMALIZATION_PROOF_SHA256, 'source_behavior': 'RECORDED_DIVERGENCE',
        'native_admission': 'WAITING_IMPLEMENTATION', 'selected_cases': proof['cases']}]


def derive_definitions(packet, items, stack_problem, root=Path(__file__).resolve().parents[3]):
    """No dummy rewards, guessed carrier, or source count promoted to definition charges."""
    out, identities, positions = [], set(), set()
    selected = {c['source_identity']['key']: c for c in stack_normalization_proof()['cases']}
    for row in packet['records']:
        source = row['source_claim']; bindings = {}
        claim_items = container_native.claim_items(source['identity']['key'], items)
        for binding in row['item_bindings']:
            location = (binding['placement_index'], binding['reward_field'], binding['reward_index'])
            if location in bindings:
                raise ValueError('duplicate variant Item binding')
            bindings[location] = binding
        charges = {(c['placement_index'], c['reward_field'], c['reward_index']): c
                   for c in row['charge_dispositions']}
        holds = [{'category': 'source', **copy.deepcopy(g)} for g in row['source_data']['missing']]
        holds += [{'category': 'source', 'code': c['reason'], 'placement_index': c['placement_index'],
                   'reward_field': c['reward_field'], 'reward_index': c['reward_index']}
                  for c in row['charge_dispositions'] if c['data_status'] != 'AUTHORED'
                  and not itemhold_charge_precedence.variant_override(source, c, items, root)]
        placements = []
        for pi, placement in enumerate(source['placements']):
            reward = copy.deepcopy(placement['reward'])
            fields = [(field, qi) for field in ('items', 'random_one_of')
                      for qi, _ in enumerate(reward.get(field, []))]
            fields += [(field, None) for field in ('container', 'written_text')
                       if field in reward and (field != 'written_text' or reward[field]['item'] is not None)]
            for field, qi in fields:
                binding = bindings[(pi, field, qi)]; ref = binding['canonical_item']
                if ref is None:
                    raise ValueError('canonical variant Item identity unavailable')
                item = claim_items.get(ref['key'])
                if item is None or item['identity'] != ref:
                    raise ValueError('canonical variant Item identity/revision changed')
                count = 1
                if qi is not None:
                    count = reward[field][qi]['count']; charge = charges.get((pi, field, qi))
                    if charge and charge['normalized_quantity']['state'] == 'KNOWN':
                        count = charge['normalized_quantity']['value']
                    reward[field][qi] = {'item': copy.deepcopy(ref), 'count': count}
                elif field == 'written_text':
                    reward[field]['item'] = copy.deepcopy(ref)
                else:
                    reward[field] = copy.deepcopy(ref)
                # Additive items are checked after canonical stack serialization.
                problem = stack_problem(item, count) if field != 'items' else None
                if problem:
                    holds.append({'category': 'item', 'code': 'ITEM_SEMANTICS_MISSING',
                        'placement_index': pi, 'reward_field': field, 'reward_index': qi,
                        'item': ref['key'], 'reason': problem})
            case = selected.get(source['identity']['key'])
            if case and pi == case['placement_index']:
                # `progress_write` is chest-quest evidence added after the pinned digest; it is no reward semantics
                if (semantic_digest({k: v for k, v in source.items() if k != 'progress_write'}) != case['source_claim_sha256']
                        or semantic_digest(items[case['item_identity']['key']]) != case['item_definition_sha256']):
                    raise ValueError('selected source/Item stack normalization inputs changed')
                serialized_item_stacks(reward, claim_items, stack_problem)
            poison_daggers.correct_canonical(source['identity']['key'], placement['position'], reward)
            global_corrections.correct_canonical(source['identity']['key'], placement['position'], reward)
            global_corrections.correct_written_text(source['identity']['key'], reward)
            for qi, quantity in enumerate(reward.get('items', [])):
                problem = stack_problem(claim_items[quantity['item']['key']], quantity['count'])
                if problem:
                    holds.append({'category': 'item', 'code': 'ITEM_SEMANTICS_MISSING',
                        'placement_index': pi, 'reward_field': 'items', 'reward_index': qi,
                        'item': quantity['item']['key'], 'reason': problem})
            witnesses = row['placement_bindings'][pi]['manifest_entries']
            uids = sorted({(w['source'], w['uid']) for entry in witnesses for w in entry['sources']})
            if not uids:
                raise ValueError('canonical variant placement has no exact source UID binding')
            appearance = int(placement['appearance']['key'].split(':item/', 1)[1])
            if (source['identity']['key'] == 'canary:reward-claim/quest/key/id3667'
                    and placement['position'] == {'x': 32576, 'y': 32216, 'z': 15}):
                # Crystal 201189f chest.lua:492-498 and the retained tile use corpse 4240.
                if appearance != 3204 or ('crystalserver', 5016) not in uids:
                    raise ValueError('KEY_3667_SOURCE_APPEARANCE_DRIFT')
                appearance = 4240
            p = {'appearance_tibia_id': appearance,
                'source_binding': {'project_position': copy.deepcopy(placement['position']),
                    'legacy_unique_ids': [{'server': server, 'unique_id': uid} for server, uid in uids]},
                'reward': reward}
            grants = [g for g in row['achievement_grants'] if g['placement_index'] == pi]
            if grants:
                if len(grants) != 1:
                    raise ValueError('ambiguous canonical Achievement grant')
                p['achievement_grant'] = copy.deepcopy(grants[0]['grant_request'])
            from reward_claim_authoring import chest_transitions
            transition = "oteryn:quest-transition/" + source["identity"]["key"].split("reward-claim/", 1)[1] + "/chest"
            if transition in chest_transitions():
                p["quest_transition"] = transition
            placements.append(p)
        marker = source['identity']['key'].split(':reward-claim/', 1)[1].replace('/', '.')
        definition = {'identity': {'key': 'oteryn:reward-claim.' + marker, 'revision': 'reward-claim-r1'},
            'claim': copy.deepcopy(source['claim']), 'placements': placements,
            'provenance': {'pilot_key': source['identity']['key'], 'pilot_revision': source['identity']['revision']},
            'definition_profile': PROFILE, 'native_admission': 'WAITING_IMPLEMENTATION',
            'readiness': 'waiting_data' if holds else 'waiting_implementation', 'data_holds': holds,
            'source_variant': copy.deepcopy(row)}
        if source.get('quest'):
            definition['quest'] = copy.deepcopy(source['quest'])
        if (definition['identity']['key'] == 'oteryn:reward-claim.kv.ornamentedshield'
                and source['placements'][0]['reward']['items'][2]['count'] == 1
                and charges[(0, 'items', 2)]['source_raw_argument'] == 1):
            # Retain the historical default-charge conflict in source_variant.
            # Clear the live hold only after the complete donor recipe qualifies.
            candidate = {**definition, 'data_holds': [g for g in holds
                if g != {'category': 'source', 'code': 'SOURCE_CHARGE_MISMATCH',
                         'placement_index': 0, 'reward_field': 'items', 'reward_index': 2}]}
            if charge_native.derive(candidate, claim_items, stack_problem) is not None:
                definition = candidate
                definition['readiness'] = 'waiting_implementation'
        native_contents = (charge_native.derive(definition, claim_items, stack_problem)
                           or container_native.derive(definition, claim_items, stack_problem))
        if native_contents is not None:
            definition['native_contents'] = native_contents
            if definition['identity']['key'] == 'oteryn:reward-claim.quest.u8_6.an_interest_in_botany.botany_almanach':
                # The donor projection retains the original once-only recipe.
                # BR wiki revision 428720 documents a seven-day replacement.
                definition['claim']['repeat'] = {'kind': 'cooldown', 'hours': 7 * 24}
        if source['identity']['key'] == poison_daggers.PILOT:
            definition['provenance']['wiki'] = poison_daggers.WIKI
            definition['claim']['requires_premium'] = True
        if marker == 'kv.shamantreasure':
            # Shaman Treasure Quest infobox: premium = yes.
            definition['claim']['requires_premium'] = True
            definition['provenance']['premium_source'] = 'https://tibia.fandom.com/index.php?curid=3797&oldid=683967'
        # Parchment Room Quest, Tibia Fandom page 3794 rev 1090710 (premium=yes).
        # Preserve the original Crystal chest claim in source_variant.
        if marker in ('quest.u7_2.parchment_room.bag', 'quest.u8_1.strong_potions.reward'):
            definition['claim']['requires_premium'] = True
        key = definition['identity']['key']
        if key in identities:
            raise ValueError('canonical variant identity collision')
        identities.add(key)
        for p in placements:
            where = tuple(p['source_binding']['project_position'][axis] for axis in ('x', 'y', 'z'))
            if where in positions:
                raise ValueError('canonical variant placement collision')
            positions.add(where)
        out.append({'definition': definition})
    return out


def validator(root):
    import jsonschema
    from referencing import Registry, Resource
    schemas = [migration.read(root, name) for name in (migration.SOURCE_SCHEMA, migration.INTERACTION_SCHEMA)]
    schemas.append(json.loads(Path(__file__).with_name('reward_claim_variant_packet.schema.json').read_text()))
    registry = Registry().with_resources((s['$id'], Resource.from_contents(s)) for s in schemas)
    return jsonschema.Draft202012Validator(canonical_schema(root), registry=registry)


def derive(root, items, stack_problem):
    evidence = json.loads(migration.metadata_path(root, migration.EVIDENCE).read_text())
    packet = migration.derive_packet(root, evidence)
    migration.validate(packet, root)
    records = derive_definitions(packet, items, stack_problem, root)
    check = validator(root)
    for record in records:
        check.validate(record['definition'])
    return records


def validate(records, root, items, stack_problem):
    expected = derive(root, items, stack_problem)
    return [] if records == expected else ['canonical variant payload/source/hold inventory differs from exact source derivation']


def native_lowering_errors(records):
    """A compiler can use this boundary before attempting the plain native model."""
    return [{'claim': r['definition']['identity']['key'], 'code': 'REWARD_CLAIM_NATIVE_LOWERING_NOT_IMPLEMENTED',
             'pending': r['definition']['source_variant']['native_lowering']['pending_implementation']}
            for r in records if r['definition'].get('definition_profile') == PROFILE
            and 'native_contents' not in r['definition']]


def extend_outputs(root, outputs, records, compact, content_dir):
    index_path = content_dir + 'index.json'; index = json.loads(outputs[index_path])
    plain_count = index['record_count']
    plain = [r for path in index['shards'] for r in json.loads(outputs[path])['records']]
    keys = [r['definition']['identity']['key'] for r in plain + records]
    positions = [tuple(p['source_binding']['project_position'][axis] for axis in ('x', 'y', 'z'))
                 for r in plain + records for p in r['definition']['placements']]
    if len(keys) != len(set(keys)) or len(positions) != len(set(positions)):
        raise ValueError('canonical plain/variant identity or placement collision')
    for shard_index, start in enumerate(range(0, len(records), 100)):
        chunk = records[start:start + 100]; end = start + len(chunk) - 1
        path = content_dir + f'reward-claim-variants-{start:05d}-{end:05d}.json'
        index['shards'].append(path)
        outputs[path] = compact({'family': 'RewardClaim', 'schema': SCHEMA,
            'definition_profile': PROFILE, 'native_admission': 'WAITING_IMPLEMENTATION',
            'shard': {'index': shard_index, 'start': start, 'end': end, 'count': len(chunk)}, 'records': chunk})
    index['record_count'] += len(records)
    index['plain_record_count'] = plain_count; index['variant_record_count'] = len(records)
    index['readiness'].update({status: sum(r['definition']['readiness'] == status for r in records)
                               for status in ('waiting_implementation', 'waiting_data')})
    index['native_admission'] = {'plain': 'EXISTING_ADMISSION', 'variants': 'WAITING_IMPLEMENTATION'}
    # Source DATA readiness remains historical; this separate exact projection
    # now reaches W15b's real, atomic container USE writer.
    index['native_container_records'] = sum('native_contents' in r['definition'] for r in records)
    outputs[index_path] = compact(index)

"""Validate and project native witnesses after the historical SOURCE replay."""
import hashlib
from pathlib import Path

from jsonschema import Draft202012Validator, ValidationError

from quest_completion_authoring import canonical, digest
from quest_data_reconcile import TOOLS
from source_fix_guard import decode_json, read_json

DIRECTORY = TOOLS + 'samples/native-witness'
SCHEMA_PATH = TOOLS + 'quest_native_witness.schema.json'
QUEST_HOLD = 'quest_native_lowering_missing'
CLAIM_HOLD = 'claim_native_lowering_missing'
AUTHORED_HOLD = 'authored_trigger_and_delivery_bindings_missing'
REWARD_CLAIMS = 'content/interactions/reward_claims/'
REWARD_ALIASES = 'content/quests/native-reward-placement-aliases'
LAST_CREEP = 'content/quests/last-creep-native.json'
BANSHEE_PENDING_CLAIM = 'oteryn:reward-claim.quest.u7_2.the_queen_of_the_banshees.reward.stone_skin_amulet'
BANSHEE_CHARGED_DEFINITION_SHA256 = '9b56aac767c31953940e0a81bccda224848f68a6edce8c2267162b31f4608cea'


def source_schema():
    return read_json(Path(__file__).with_name('quest_native_witness.schema.json'))


def extend_schemas(tree, authored, witness_schema):
    """Keep the pinned SOURCE and authored schemas as the unwitnessed profiles."""
    witness = dict(witness_schema['$defs']['witness'])
    witness['properties'] = {
        **witness['properties'], 'status': {'enum': ['applied', 'pending', 'recorded']},
    }
    witness['required'] = [*witness['required'], 'status']
    witness['if'] = {'properties': {'commit': {'const': 'PENDING_PG'}}}
    witness['then'] = {'properties': {'status': {'const': 'pending'}}}
    witness['else'] = {'properties': {'status': {'enum': ['applied', 'recorded']}}}
    witness_schema['$defs']['projection'] = witness

    source = tree['$defs']['sourceQuest']
    provenance = {
        'type': 'object',
        'additionalProperties': False,
        'required': ['witnesses', 'prior_holds', 'prior_readiness'],
        'properties': {
            'witnesses': {'type': 'array', 'minItems': 1,
                          'items': {'$ref': witness_schema['$id'] + '#/$defs/projection'}},
            'prior_readiness': {'enum': ['waiting_data', 'waiting_native_bindings']},
        },
    }
    source['properties']['native_witness'] = {
        **provenance,
        'properties': {
            **provenance['properties'],
            'prior_holds': {'type': 'array', 'minItems': 1, 'items': {'$ref': '#/$defs/missingData'}},
        },
    }

    applied = {'status': {'const': 'applied'}}
    quest_witness = {'properties': {
        **applied,
        'subject': {'properties': {'kind': {'const': 'quest'}}},
        'hold': {'properties': {'code': {'const': QUEST_HOLD}}},
    }}
    applied_quest = {
        'required': ['native_witness'],
        'properties': {'native_witness': {'properties': {
            'witnesses': {'contains': quest_witness},
        }}},
    }
    _, by_kind, by_readiness = source['allOf']
    non_reward = by_kind['else']
    non_reward['if'] = {'not': applied_quest}
    non_reward['then'] = {'properties': non_reward.pop('properties')}
    claim_count = by_readiness['then']['properties'].pop('claims')
    by_readiness['then'].update({
        'if': applied_quest,
        'else': {'properties': {'claims': claim_count}},
    })

    original_holds = authored['properties']['missing_data']
    authored['properties']['native_witness'] = {
        **provenance,
        'properties': {**provenance['properties'], 'prior_holds': original_holds},
    }
    authored['properties']['missing_data'] = {'type': 'array'}
    authored['properties']['readiness'] = {'enum': ['waiting_native_bindings', 'definition_ready']}
    authored['if'] = {'properties': {'readiness': {'const': 'definition_ready'}}}
    authored['then'] = {
        'required': ['native_witness'],
        'properties': {
            'missing_data': {'const': []},
            'native_witness': {'properties': {
                'witnesses': {'contains': {'properties': applied}},
            }},
        },
    }
    authored['else'] = {'properties': {'missing_data': original_holds}}


def authored_profile(definition):
    return definition.get('definition_profile') == 'oteryn_authored_v1'


def subjects(definition, recipe, claims):
    identity = definition['identity']
    revision = identity['revision']
    authored = authored_profile(definition)
    quest_holds = {canonical({'code': QUEST_HOLD})}
    if authored:
        quest_holds.add(canonical({'code': AUTHORED_HOLD}))
    known = {('quest', identity['key'], revision): quest_holds}
    for stage in recipe['stages']:
        known['stage', stage['key'], revision] = quest_holds
    if authored:
        from authored_quest_authoring import reward_subjects
        for key in reward_subjects(recipe):
            known['claim', key, revision] = quest_holds
    for ref in definition.get('claims', []):
        claim = claims[ref['key'], ref['revision']]
        known['claim', ref['key'], ref['revision']] = {canonical({
            'code': CLAIM_HOLD, 'source_key': claim['provenance']['pilot_key'],
        })}
    return known


def has_entry(value, entry):
    if isinstance(value, dict):
        return (isinstance(value.get(entry), dict)
                or any(value.get(field) == entry for field in ('id', 'key', 'entry', 'quest', 'claim'))
                or any(has_entry(child, entry) for child in value.values()))
    if isinstance(value, list):
        return any(has_entry(child, entry) for child in value)
    return False


def pending_banshee_charge(witness, definition):
    """Recognize only the pinned native UID 6056 one-charge delivery, not a ready claim."""
    return (witness['commit'] == 'PENDING_PG'
            and witness['subject']['kind'] == 'claim'
            and witness['subject']['key'] == BANSHEE_PENDING_CLAIM
            and witness['native']['path'] == REWARD_CLAIMS + 'reward-claims-00100-00199.json'
            and digest({key: value for key, value in definition.items()
                        if key != '_source_baseline_item_hold'}) == BANSHEE_CHARGED_DEFINITION_SHA256)


def verify_native(root, witness, cache, *, reward_claim):
    native = witness['native']
    relative = native['path']
    alias = relative == REWARD_ALIASES + '.json' or relative.startswith(REWARD_ALIASES + '/r4_')
    if reward_claim != (relative.startswith(REWARD_CLAIMS) or alias):
        raise ValueError('native RewardClaim shards and RewardClaim subjects must be used together')
    if relative not in cache:
        candidate = root.resolve() / relative
        path = candidate.resolve()
        if path != candidate or not path.is_file():
            raise ValueError(f'native path missing in the tree: {relative}')
        raw = path.read_bytes()
        cache[relative] = (decode_json(raw.decode('utf-8')), hashlib.sha256(raw).hexdigest())
    document, _ = cache[relative]
    entry = native['entry']
    pending = witness['commit'] == 'PENDING_PG'
    if alias:
        subject = witness['subject']
        aliases = document.get('aliases') if isinstance(document, dict) and document.get('schema') == 1 else None
        if not isinstance(aliases, list) or not any(
                isinstance(row, dict) and row.get('claim') == entry == subject['key']
                and row.get('expected_revision') == subject['revision'] for row in aliases):
            raise ValueError(f'native entry missing in {relative}: {entry}')
        if not pending or witness['admitted'] != {'kind': 'delivery', 'id': entry}:
            raise ValueError(f'native claim delivery is not admitted: {entry}')
        return
    if reward_claim:
        variant = relative.startswith(REWARD_CLAIMS + 'reward-claim-variants-')
        schema = ('OTERYN_REWARD_CLAIM_VARIANT_SHARD/v1' if variant
                  else 'OTERYN_REWARD_CLAIM_SHARD/v1')
        if (not isinstance(document, dict)
                or document.get('schema') != schema
                or document.get('family') != 'RewardClaim'
                or not isinstance(document.get('records'), list)):
            raise ValueError(f'invalid native RewardClaim shard: {relative}')
        definitions = [row['definition'] for row in document['records']
                       if isinstance(row, dict) and isinstance(row.get('definition'), dict)
                       and isinstance(row['definition'].get('identity'), dict)
                       and row['definition']['identity'].get('key') == entry]
        if not definitions:
            raise ValueError(f'native entry missing in {relative}: {entry}')
        subject = witness['subject']
        identity = {'key': subject['key'], 'revision': subject['revision']}
        matches = [definition for definition in definitions if definition['identity'] == identity]
        if len(matches) != 1:
            raise ValueError(f'native claim entry does not match subject {identity}')
        definition = matches[0]
        placements = definition.get('placements')
        if (witness['admitted'] != {'kind': 'delivery', 'id': entry}
                or not (definition.get('readiness') == 'ready' or (variant and pending)
                        or pending_banshee_charge(witness, definition))
                or not isinstance(placements, list) or not placements):
            raise ValueError(f'native claim delivery is not admitted: {entry}')
        return
    if relative == LAST_CREEP and isinstance(document, dict):
        forms = document.get('forms')
        if isinstance(forms, list) and any(
                isinstance(form, dict) and form.get('callback') == entry for form in forms):
            return
    if not has_entry(document, entry):
        raise ValueError(f'native entry missing in {relative}: {entry}')


def prepare(root, definition, packet, claims, native_files):
    recipe = (definition.get('recipe')
              or definition.get('oteryn_recipe', {}).get('payload', {}).get('recipe'))
    if recipe is None:
        raise ValueError('quest has no selected recipe')
    expected = 'sha256:' + digest(recipe)
    known = subjects(definition, recipe, claims)
    holds = definition['missing_data']
    authored = authored_profile(definition)
    seen, qualified, cleared = set(), set(), set()
    for witness in packet['witnesses']:
        subject = witness['subject']
        kind, key = subject['kind'], subject['key']
        identity = (kind, key, subject['revision'])
        hold = witness['hold']
        encoded = canonical(hold)
        if identity not in known:
            raise ValueError(f'unknown subject: {identity}')
        if (kind == 'claim' and key == BANSHEE_PENDING_CLAIM and encoded in known[identity]
                and hold not in holds and pending_banshee_charge(witness, claims[key, subject['revision']])
                and any(resolution['hold'] == 'claim_item_semantics_missing'
                        and resolution['target'] == hold['source_key']
                        for resolution in definition.get('data_reconciliation', {}).get('resolutions', []))):
            holds = [*holds, hold]
        if holds.count(hold) != 1 or encoded not in known[identity]:
            raise ValueError(f'hold not present for subject {identity}: {hold}')
        if (identity, encoded) in seen:
            raise ValueError(f'duplicate witness for subject {identity}: {hold}')
        seen.add((identity, encoded))
        if witness['recipe_digest'] != expected:
            raise ValueError(f'recipe digest mismatch for subject {identity}: expected {expected}')
        verify_native(root, witness, native_files,
                      reward_claim=kind == 'claim' and (key, subject['revision']) in claims)
        if witness['commit'] == 'PENDING_PG':
            continue
        qualified.add((kind, key))
        if not authored and kind != 'stage':
            cleared.add(encoded)

    if authored:
        from authored_quest_authoring import covered_native_holds
        cleared = {canonical(hold) for hold in covered_native_holds(definition, qualified)}
    witnesses = []
    for witness in packet['witnesses']:
        if witness['commit'] == 'PENDING_PG':
            status = 'pending'
        elif (canonical(witness['hold']) in cleared
              and (authored or witness['subject']['kind'] != 'stage')):
            status = 'applied'
        else:
            status = 'recorded'
        witnesses.append({**witness, 'status': status})
    return [hold for hold in holds if canonical(hold) not in cleared], witnesses


def apply(root, records, claims, *, directory=None):
    """Validate every packet before changing any records. Return the input pins."""
    paths = sorted((directory if directory is not None else root / DIRECTORY).glob('*.json'))
    if not paths:
        return []
    validator = Draft202012Validator(source_schema())
    definitions = {r['definition']['identity']['key']: r['definition'] for r in records}
    claim_lookup = {(c['identity']['key'], c['identity']['revision']): c for c in claims}
    seen, accepted, native_files, inputs = set(), [], {}, []
    for path in paths:
        try:
            if path.is_symlink() or not path.resolve().is_relative_to(root.resolve()):
                raise ValueError('witness packet must be a repository file')
            raw = path.read_bytes()
            packet = decode_json(raw.decode('utf-8'))
            validator.validate(packet)
            key = packet['quest_key']
            if key in seen:
                raise ValueError(f'duplicate quest witness packet: {key}')
            seen.add(key)
            if path.stem != key.removeprefix('oteryn:quest.'):
                raise ValueError(f'witness filename does not match quest key: {key}')
            definition = definitions.get(key)
            if definition is None or definition['identity']['revision'] != packet['quest_revision']:
                raise ValueError(f'unknown quest key or revision: {key} {packet["quest_revision"]}')
            holds, witnesses = prepare(root, definition, packet, claim_lookup, native_files)
            accepted.append((definition, holds, witnesses))
            inputs.append({'path': path.relative_to(root).as_posix(),
                           'sha256': hashlib.sha256(raw).hexdigest()})
        except (ValidationError, ValueError) as error:
            detail = error.message if isinstance(error, ValidationError) else str(error)
            raise ValueError(f'{path.name}: {detail}') from error

    for definition, holds, witnesses in accepted:
        definition['native_witness'] = {
            'prior_readiness': definition['readiness'],
            'prior_holds': definition['missing_data'],
            'witnesses': witnesses,
        }
        definition['missing_data'] = holds
        if not holds:
            definition['readiness'] = 'definition_ready'
    inputs.extend({'path': path, 'sha256': sha} for path, (_, sha) in sorted(native_files.items()))
    return inputs


def restore(definition):
    provenance = definition.pop('native_witness', None)
    if provenance is not None:
        definition['missing_data'] = provenance['prior_holds']
        definition['readiness'] = provenance['prior_readiness']


def source_shard_digest(raw):
    """Hash the pre-witness shard for citations embedded in published plans."""
    shard = decode_json(raw.decode('utf-8'))
    definitions = [row['definition'] for row in shard['records']]
    if any('native_witness' in definition for definition in definitions):
        for definition in definitions:
            restore(definition)
        raw = (canonical(shard) + '\n').encode('utf-8')
    return hashlib.sha256(raw).hexdigest()

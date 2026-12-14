"""Apply reviewed data packets to canonical Quest definitions after SOURCE replay."""
import copy
import hashlib
import json
from pathlib import Path

from jsonschema import Draft202012Validator, ValidationError

from source_fix_guard import decode_json, read_json

TOOLS = 'tools/content-schema/quest-authoring/'
DIRECTORY = TOOLS + 'samples/data-reconcile'
SCHEMA_PATH = TOOLS + 'quest_data_reconcile.schema.json'
HOLD_CODES = frozenset({
    'claim_content_missing', 'claim_item_semantics_missing', 'claim_source_data_missing',
    'gate_source_gap', 'reported_source_gap', 'requirement_unknown', 'source_kind_log_flag_conflict',
    'source_readiness_missing', 'source_reference_missing',
})
NATIVE_HOLDS = frozenset({
    'authored_trigger_and_delivery_bindings_missing', 'claim_native_lowering_missing',
    'quest_native_lowering_missing',
})
WIKI_PROVIDERS = frozenset({
    'tibiawiki_br', 'tibia_fandom', 'www.tibiawiki.com.br', 'tibiawiki.com.br', 'tibia.fandom.com',
    'https://www.tibiawiki.com.br', 'https://tibiawiki.com.br', 'https://tibia.fandom.com',
})


def source_schema():
    return read_json(Path(__file__).with_name('quest_data_reconcile.schema.json'))


def extend_schema(schema):
    """Allow the optional canonical projection while retaining the pinned SOURCE schema."""
    properties = schema['$defs']['sourceQuest']['properties']
    resolution = source_schema()['$id'] + '#/$defs/resolution'
    properties['data_reconciliation'] = {
        'type': 'object',
        'additionalProperties': False,
        'required': ['packet', 'resolutions', 'prior_holds', 'prior_requirements'],
        'properties': {
            'packet': {
                'type': 'object',
                'additionalProperties': False,
                'required': ['path', 'sha256'],
                'properties': {
                    'path': {'type': 'string', 'pattern': '^' + DIRECTORY + r'/[a-z0-9_.-]+\.json$'},
                    'sha256': {'type': 'string', 'pattern': '^[a-f0-9]{64}$'},
                },
            },
            'resolutions': {'type': 'array', 'minItems': 1, 'items': {'$ref': resolution}},
            'prior_holds': {'type': 'array', 'minItems': 1, 'items': {'$ref': '#/$defs/missingData'}},
            'prior_requirements': properties['requirements'],
        },
    }


def validate_value(entry):
    source = entry['source']
    if 'repository' in source:
        path = source['path']
        if (any(part in ('.', '..', '') for part in path.split('/'))
                or any(part in ('.', '..') for part in source['repository'].split('/'))
                or '\\' in path or ':' in path or any(ord(char) < 32 for char in path)):
            raise ValueError('invalid source repository or path')
    elif source['wiki'].casefold().replace(' ', '_') not in WIKI_PROVIDERS:
        raise ValueError('invalid source wiki provider')
    # The general value may contain structured witness data, which must be JSON.
    json.dumps(entry['value'], allow_nan=False)
    if entry['hold'] == 'requirement_unknown':
        target, value = entry['target'], entry['value']
        if target == 'premium' and type(value) is not bool:
            raise ValueError('premium resolution requires a boolean value')
        if target == 'min_level' and (type(value) is not int or value < 0):
            raise ValueError('min_level resolution requires a nonnegative integer value')


def prepare(definition, packet):
    holds = definition['missing_data']
    hold_indexes = {}
    for i, hold in enumerate(holds):
        identity = (hold['code'], hold.get('field', hold.get('source_key')))
        hold_indexes.setdefault(identity, []).append(i)
    seen, resolved = set(), set()
    requirements = dict(definition['requirements'])
    for entries, is_resolution in ((packet['resolutions'], True), (packet['unresolved'], False)):
        for entry in entries:
            code, target = identity = (entry['hold'], entry['target'])
            if identity in seen:
                raise ValueError(f'duplicate hold entry: {identity}')
            seen.add(identity)
            matches = hold_indexes.get(identity, [])
            if is_resolution and code in NATIVE_HOLDS:
                raise ValueError(f'native hold cannot be resolved by data: {identity}')
            if len(matches) != 1:
                raise ValueError(f'expected exactly one matching hold: {identity}')
            if is_resolution:
                if code not in HOLD_CODES:
                    raise ValueError(f'unsupported data hold: {identity}')
                validate_value(entry)
                resolved.add(matches[0])
                if code == 'requirement_unknown':
                    requirements[target] = entry['value']
    return requirements, [hold for i, hold in enumerate(holds) if i not in resolved]


def apply(root, records):
    """Validate the whole batch before applying any definition changes."""
    directory = root / DIRECTORY
    paths = sorted(directory.glob('*.json'))
    if not paths:
        return []
    validator = Draft202012Validator(source_schema())
    definitions = {r['definition']['identity']['key']: r['definition'] for r in records}
    seen, accepted = set(), []
    for path in paths:
        try:
            if path.is_symlink() or not path.resolve().is_relative_to(root.resolve()):
                raise ValueError('packet must be a repository file')
            raw = path.read_bytes()
            packet = decode_json(raw.decode('utf-8'))
            validator.validate(packet)
            key = packet['quest_key']
            if key in seen:
                raise ValueError(f'duplicate quest packet: {key}')
            seen.add(key)
            if path.stem != key.removeprefix('oteryn:quest.'):
                raise ValueError(f'packet filename does not match quest key: {key}')
            definition = definitions.get(key)
            if definition is None or definition['readiness'] != 'waiting_data':
                raise ValueError(f'quest must be an existing waiting_data definition: {key}')
            requirements, holds = prepare(definition, packet)
            descriptor = {'path': path.relative_to(root).as_posix(),
                          'sha256': hashlib.sha256(raw).hexdigest()}
            accepted.append((definition, packet['resolutions'], requirements, holds, descriptor))
        except (ValidationError, ValueError) as error:
            detail = error.message if isinstance(error, ValidationError) else str(error)
            raise ValueError(f'{path.name}: {detail}') from error
    for definition, resolutions, requirements, holds, descriptor in accepted:
        if resolutions:
            definition['data_reconciliation'] = {
                'packet': descriptor,
                'resolutions': resolutions,
                'prior_holds': copy.deepcopy(definition['missing_data']),
                'prior_requirements': definition['requirements'],
            }
            definition['requirements'] = requirements
            definition['missing_data'] = holds
            definition['readiness'] = 'waiting_data' if holds else 'definition_ready'
    return [descriptor for _, _, _, _, descriptor in accepted]


def restore(definition):
    """Remove the canonical overlay before existing SOURCE comparisons."""
    reconciliation = definition.pop('data_reconciliation', None)
    if reconciliation is not None:
        definition['requirements'] = reconciliation['prior_requirements']
        definition['missing_data'] = reconciliation['prior_holds']
        definition['readiness'] = 'waiting_data'

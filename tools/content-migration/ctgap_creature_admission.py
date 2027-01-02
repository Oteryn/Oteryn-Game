"""Stage the CTGAP Wiki creature cohort through the WorldProject Creature mapper."""

import copy
import hashlib
import json
import re
import sys
from decimal import Decimal

from creature_admission_stage import Mapper, Stage, exact_definition_refs

PARTS = ('monster', 'dependencies', 'catalog', 'manifest')
AUTHORING = 'tools/content-schema/monster-authoring'
DIRECTORIES = (
    f'{AUTHORING}/samples/ctgap-crea-a',
    f'{AUTHORING}/samples/ctgap-crea-b',
    f'{AUTHORING}/wiki-authored/ctgap-crea-c',
    f'{AUTHORING}/samples/wiki-authored-2026-12-02',
    f'{AUTHORING}/samples/ctgap-crev-a',
    'content/creatures/authoring/ctgap-crev-b',
    f'{AUTHORING}/samples/ctgap-crev-c',
    f'{AUTHORING}/samples/ctgap-crev-d',
    f'{AUTHORING}/wiki-authored/cook-quest',
)
SOURCE = 'oteryn:source.tibiawiki'
REVISION = 'tibiawiki-fandom:890a5121eed999f0818c1797fff8b9c2:ctgap'
BATCH = 'ctgap-wiki-creatures-2026-12-02'
CHAYENNE = 'oteryn:creature.chayenne'
BESTIARY_CLASSES = {'albino dragon': 'Dragon', 'elder forest fury': 'Magical'}
SPELL_APPEARANCES = 'content/presentations/bindings/spell-appearances.json'


def bundles(root, read):
    for directory in DIRECTORIES:
        folder = root / directory
        for path in sorted(folder.glob('*.json')):
            if '.' in path.stem:
                continue
            document = read(path)
            if 'monster' in document:
                yield path, document
            else:
                yield path, {'monster': document, **{
                    field: read(path.with_suffix(f'.{field}.json'))
                    for field in PARTS[1:]
                }}
        for path in sorted(folder.glob('*/monster.json')):
            yield path, {field: read(path.with_name(f'{field}.json')) for field in PARTS}


class CanonicalMapper(Mapper):
    def key(self, family, key):
        if key.startswith('oteryn:'):
            return key
        return super().key(family, key)


def stage(root, *, expected_digest=None):
    """Validate authoring inputs, or stage the exact cohort pinned for installation."""
    validate = None
    if expected_digest is None:
        sys.path.insert(0, str(root / AUTHORING))
        from validate_monster import validate

    digest = hashlib.sha256()

    def read(path):
        raw = path.read_bytes()
        locator = path.relative_to(root).as_posix().encode('utf-8')
        # Bind both the layout and the exact bytes parsed by the same reader.
        for part in (locator, raw):
            digest.update(len(part).to_bytes(8, 'big'))
            digest.update(part)
        return json.loads(raw.decode('utf-8'), parse_float=Decimal)

    documents = list(bundles(root, read))
    cohort_digest = digest.hexdigest()
    if expected_digest is not None and cohort_digest != expected_digest:
        raise ValueError(f'CTGAP Creature cohort digest mismatch: {cohort_digest} != {expected_digest}')
    if validate is not None:
        for path, bundle in documents:
            errors = validate(*(bundle[field] for field in PARTS))
            if errors:
                raise ValueError(f'{path}: {errors}')

    items = json.loads((root / 'imports/crystalserver/bindings/items.json').read_bytes())
    item_map = {
        int(row['external_id']): row['target']['key']
        for row in items['bindings']
        if row['disposition'] == 'EXACT' and row['external_id'].isdecimal()
    }
    cohort = Stage(CanonicalMapper(item_map))
    sources = {}
    for path, bundle in documents:
        monster = bundle['monster']
        creature = monster['creature']
        key = cohort.mapper.key('Creature', creature['identity']['key'])
        if key in sources:
            raise ValueError(f'duplicate CTGAP Creature {key}')
        page = next(source for source in bundle['manifest']['sources']
                    if source.get('kind') == 'mediawiki')
        sources[key] = str(page['page_id'])
        if key == CHAYENNE:
            # Preserve the existing donor definition. Add the independent Wiki binding.
            continue
        creature.setdefault('system_eligibility', {
            'prey': False, 'exclusive_prey': False, 'forge': False, 'reward_boss': False,
        })
        creature.setdefault('spawn_eligibility', {
            'period': 'all', 'ignore_period_underground': False,
            'blocked_by_nearby_players': False,
        })
        if (bestiary := creature.get('bestiary')) is not None:
            bestiary['class'] = BESTIARY_CLASSES.get(bestiary['class'], bestiary['class'])
        if (boss := creature.get('bosstiary')) is not None:
            boss['category'] = boss['category'].lower()
        if 'loot' in monster:
            # An absent sampled drop is represented by the roll probability.
            # The runtime quantity range applies only after a successful roll.
            entries = monster['loot']['entries']
            entries[:] = [
                entry | {'min_count': max(1, entry['min_count'])}
                for entry in entries
                if entry['min_count'] or entry['probability_percent']
            ]
            if not entries:
                del creature['loot']
                del monster['loot']
            else:
                # CTRAIN2 residuals use zero for unknown rates. Keep the named
                # table even when no roll qualifies (the major anomalies).
                entries[:] = [e for e in entries if e["probability_percent"]]
        cohort.stage_dependencies(bundle['dependencies'], str(path))
        cohort.stage_monster(monster, str(path), {
            'source_key': SOURCE,
            'source_revision': REVISION,
            'identity_namespace': 'mediawiki/page_id',
            'external_id': sources[key],
        })
    if len(sources) != 246 or CHAYENNE not in sources:
        raise ValueError(f'CTGAP Creature cohort drift: {len(sources)} bundles')
    cohort.bindings.append({
        'source_key': SOURCE, 'source_revision': REVISION,
        'identity_namespace': 'mediawiki/page_id', 'external_id': sources[CHAYENNE],
        'target': {'family': 'Creature', 'key': CHAYENNE, 'revision': 'definition-r1'},
        'disposition': 'EXACT',
    })
    if len(set(sources.values())) != len(sources):
        raise ValueError('duplicate CTGAP MediaWiki page ID')
    return cohort, cohort_digest


def identity(row):
    return row['family'], row['key'], row['revision']


def ours(binding):
    """A source is its key plus its revision; another source may carry this batch's revision string."""
    return (binding['source_key'], binding['source_revision']) == (SOURCE, REVISION)


def foreign_loot_keys(reference, bindings):
    """Installed Loot tables that another source binds or that a Creature not solely bound to this batch references."""
    other = {row['target']['key'] for row in bindings if not ours(row)}
    solely = {row['target']['key'] for row in bindings
              if ours(row) and row['target']['family'] == 'Creature'} - other
    keys = {row['target']['key'] for row in bindings
            if not ours(row) and row['target']['family'] == 'Loot'}
    for row in reference:
        if row['identity']['family'] != 'Loot' and row['identity']['key'] not in solely:
            keys.update(key for family, key, _ in exact_definition_refs(row) if family == 'Loot')
    return keys & {row['identity']['key'] for row in reference if row['identity']['family'] == 'Loot'}


def admit_row(by_identity, row, field, source_profile):
    """Add one cohort row; a re-sourced Loot table of the same identity replaces the installed one."""
    key = identity(row[field])
    previous = by_identity.setdefault(key, row)
    if previous == row:
        return
    if key[0] == 'Loot':
        by_identity[key] = row
    elif field != 'target' or source_profile(previous) != source_profile(row):
        raise ValueError(f'CTGAP conflicts with an existing {field}: {key}')


def illusion_targets(document):
    return {identity(row['creature']) for row in document['records'] if row['creature'] is not None}


def native_authoring(authoring, presentation, has_illusion_source):
    """Keep display outfits independently of the stronger illusion source requirement."""
    binding = presentation['profile'].get('asset_binding') or ''
    flags = authoring['profile']['details']['flags']
    if flags['illusionable'] and binding.startswith('canary.appearance:outfit/') and not has_illusion_source:
        authoring = copy.deepcopy(authoring)
        authoring['profile']['details']['flags']['illusionable'] = False
    return authoring


def admit_drome_outfits(root, creatures, presentations):
    """Join the named 15.30 client outfits to the admitted Drome presentations."""
    source = root / 'tools/content-schema/native-gameplay/tibiadrome-source-profile.json'
    pool = json.loads(source.read_bytes())['pool']
    targets = {row['profile']['target']['key']: identity(row['presentation'])
               for row in creatures['records']}
    profiles = {identity(row['target']): row['data']['profile']
                for row in presentations['records']}
    if len(pool) != 5 or len({row['asset_binding'] for row in pool}) != 5:
        raise ValueError('Drome requires five distinct source outfits')
    for row in pool:
        key = 'oteryn:creature.' + row['name'].lower()
        profile = profiles[targets[key]]
        binding = row['asset_binding']
        if profile.get('selection') != 'Invisible' and profile.get('asset_binding') != binding:
            raise ValueError(f'Drome source outfit conflicts with {key}')
        profile.pop('selection', None)
        profile['asset_binding'] = binding


def install(root, world):
    """Add the cohort before generating World pins and the playable content tree.

    Returns the creatures whose Loot table another source owns; their chances stay as installed.
    """
    receipts = json.loads((root / 'content/world/provenance/imports.json').read_bytes())
    pins = [row['source_artifact_sha256'] for row in receipts['batches']
            if (row['batch_id'], row['source_revision']) == (BATCH, REVISION)]
    if len(pins) != 1 or not isinstance(pins[0], str) or not re.fullmatch('[0-9a-f]{64}', pins[0]):
        raise ValueError('CTGAP Creature cohort requires one valid provenance digest')
    return _write_cohort(root, world, *stage(root, expected_digest=pins[0]))


def refresh_authoring(root, world):
    """Regenerate the provenance pin after validating the exact new source bytes."""
    _write_cohort(root, world, *stage(root))


def _write_cohort(root, world, cohort, digest):
    from cake_native_successor import source_profile
    from creature_reference_corrections import corrected, load_facts
    from import_spell_families import canonical_bytes
    from questpc7_world_seal import refresh

    # An installed package already carries the reviewed corrections of these rows.
    records, profiles = corrected(
        list(cohort.records.values()), list(cohort.profiles.values()), load_facts(root)
    )
    locators = (
        'definitions/reference.json',
        'definitions/declarations.json',
        'provenance/sources.json',
        'provenance/imports.json',
    )
    documents = [json.loads((world / path).read_bytes()) for path in locators]
    reference, declarations, sources, imports = documents

    existing = {identity(row['identity']): row for row in reference['records']}
    available = existing | {identity(row['identity']): row for row in records}
    for binding in cohort.bindings:
        if identity(binding['target']) not in available:
            raise ValueError(f'CTGAP source binding target missing: {binding}')
    for row in (*records, *profiles):
        missing = set(exact_definition_refs(row)) - available.keys()
        if missing:
            raise ValueError(f'CTGAP references missing from WorldProject: {sorted(missing)}')

    vocabulary = (root / 'crates/gameplay/content/src/content/project/v2.rs').read_text()
    families = vocabulary.split('pub enum ProjectV2Family {', 1)[1].split('\n}', 1)[0]
    order = {
        {'Npc': 'NPC', 'ItemConversion': 'item_conversion'}.get(name, name): index
        for index, name in enumerate(re.findall(r'^    ([A-Za-z]+),$', families, re.MULTILINE))
    }

    foreign_loot = foreign_loot_keys(reference['records'], sources['source_identity_bindings'])
    skipped = set()
    for rows, additions, field in (
        (reference['records'], records, 'identity'),
        (declarations['authoring_profiles'], profiles, 'target'),
    ):
        by_identity = {identity(row[field]): row for row in rows}
        for row in additions:
            if row[field]['family'] == 'Loot' and row[field]['key'] in foreign_loot:
                skipped.add(row[field]['key'])  # another source owns this table: keep it as installed
                continue
            admit_row(by_identity, row, field, source_profile)
        rows[:] = sorted(by_identity.values(), key=lambda row: (
            order[row[field]['family']] if field == 'target' else row[field]['family'],
            row[field]['key'], row[field]['revision'],
        ))

    sources['sources'] = sorted([
        # Another source may share this batch's import receipt; drop only this source's row.
        row for row in sources['sources'] if (row['key'], row['revision']) != (SOURCE, REVISION)
    ] + [{
        'key': SOURCE, 'import_batch_id': BATCH, 'revision': REVISION,
        'sha256': digest, 'evidence': 'Derived',
    }], key=lambda row: (row['key'], row['revision']))
    sources['source_identity_bindings'] = sorted([
        row for row in sources['source_identity_bindings'] if not ours(row)
    ] + cohort.bindings, key=lambda row: tuple(row[field] for field in (
        'source_key', 'source_revision', 'identity_namespace', 'external_id',
    )))
    imports['batches'] = sorted([
        row for row in imports['batches'] if row['batch_id'] != BATCH
    ] + [{
        'batch_id': BATCH,
        'source_repository': 'tibia.fandom.com',
        'source_revision': REVISION,
        'source_artifact_sha256': digest,
        'access_disposition': 'PENDING',
        'source_generation_profile': 'OTERYN_CREATURE_ADMISSION_STAGED/v1',
        'importer': 'OTERYN_CREATURE_ADMISSION_STAGED/v1',
        'mapper': 'creature_admission_stage.py',
        'mapper_revision': 'creature-admission-r1',
        'mapper_sha256': hashlib.sha256(
            (root / 'tools/content-migration/creature_admission_stage.py').read_bytes()
        ).hexdigest(),
        'candidates': [],
        'reimport_states': [],
    }], key=lambda row: row['batch_id'])

    for path, document in zip(locators, documents, strict=True):
        (world / path).write_bytes(canonical_bytes(document))
    refresh(root, world)
    return sorted(row['identity']['key'] for row in records
                  if (row.get('loot') or {}).get('key') in skipped)


def apply_native(root, generated):
    """Project the World cohort into the existing Creature and Presentation providers."""
    from cake_native_successor import (
        CREATURES,
        PRESENTATIONS,
        read_project_document,
        union_profiles,
    )
    from crystal_creature_parity import RACES
    from import_spell_families import canonical_bytes

    sources = json.loads((root / 'content/world/provenance/sources.json').read_bytes())
    keys = {
        row['target']['key'] for row in sources['source_identity_bindings']
        if ours(row)
    }
    if not keys:
        return
    if len(keys) != 246 or CHAYENNE not in keys:
        raise ValueError('CTGAP native source cohort drift')
    keys.remove(CHAYENNE)
    declarations = read_project_document(root, 'definitions/declarations.json')['authoring_profiles']
    profiles = {identity(row['target']): row['data'] for row in declarations}
    reference = read_project_document(root, 'definitions/reference.json')
    linked = illusion_targets(json.loads(generated[SPELL_APPEARANCES]))
    rows = [
        {'definition': row, 'authoring': native_authoring(
            profiles[identity(row['identity'])], profiles[identity(row['presentation'])],
            identity(row['identity']) in linked,
        )}
        for row in reference['records'] if row['identity']['key'] in keys
    ]
    # Distinct archived page IDs attest the historical variants that share a name.
    display_aliases = {
        'oteryn:creature.devovorga_invincible': 'oteryn:creature.devovorga',
        'oteryn:creature.major_timedisplaced_anomaly_issavi': 'oteryn:creature.major_timedisplaced_anomaly_fiehonja',
        'oteryn:creature.major_timedisplaced_anomaly_rascacoon': 'oteryn:creature.major_timedisplaced_anomaly_fiehonja',
        'oteryn:creature.mindmasher_weak': 'oteryn:creature.mindmasher',
        'oteryn:creature.minor_timedisplaced_anomaly_greenshore': 'oteryn:creature.minor_timedisplaced_anomaly_ankrahmun',
        'oteryn:creature.minor_timedisplaced_anomaly_rookgaard': 'oteryn:creature.minor_timedisplaced_anomaly_ankrahmun',
        'oteryn:creature.queen_nostalgia_2': 'oteryn:creature.queen_nostalgia_1',
        'oteryn:creature.queen_nostalgia_3': 'oteryn:creature.queen_nostalgia_1',
        'oteryn:creature.queen_nostalgia_4': 'oteryn:creature.queen_nostalgia_1',
        'oteryn:creature.queen_nostalgia_5': 'oteryn:creature.queen_nostalgia_1',
        'oteryn:creature.timedisplaced_anomaly_chazorai': 'oteryn:creature.timedisplaced_anomaly_banuta',
        'oteryn:creature.timedisplaced_anomaly_warzone': 'oteryn:creature.timedisplaced_anomaly_banuta',
    }
    creatures, presentations, appended = union_profiles(
        json.loads(generated[CREATURES]), json.loads(generated[PRESENTATIONS]),
        rows, declarations, preserve_existing_display_aliases=True,
        source_display_aliases=display_aliases,
    )
    missing = keys - {row['key'] for row in appended}
    if missing:
        raise ValueError(f'CTGAP native Creature admission incomplete: {sorted(missing)}')
    admit_drome_outfits(root, creatures, presentations)
    creatures['records'].sort(key=lambda row: identity(row['profile']['target']))
    presentations['records'].sort(key=lambda row: identity(row['target']))
    generated[CREATURES] = canonical_bytes(creatures)
    generated[PRESENTATIONS] = canonical_bytes(presentations)

    from build_creature_races import DEFAULT, dumps

    races = json.loads(generated[RACES])
    records = {identity(row['creature']): row for row in races['records']}
    for target in appended:
        records.setdefault(identity(target), {
            'creature': target, 'race': DEFAULT, 'disposition': 'no_monster_file', 'source': None,
        })
    races['records'] = [records[key] for key in sorted(records)]
    races['record_count'] = len(records)
    generated[RACES] = dumps(races).encode()

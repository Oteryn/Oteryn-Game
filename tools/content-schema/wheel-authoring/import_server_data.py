"""Export qualified authoring data into the server's data-only ruleset catalogue."""
import hashlib
import json
import sys
from pathlib import Path
from wheel_authoring import ROOT, icon, read, validate, validate_evidence

REPO = ROOT.parents[2]
DIRECTORY = REPO / 'rulesets/progression/wheel-of-destiny'
GEM_VOCATION_FIELDS = ('gem_family', 'gem_names', 'basic_mods_position_1',
                       'basic_mods_position_2', 'supreme_mods')


def encoded(value):
    return json.dumps(value, indent=2, allow_nan=False) + '\n'


def extend_supreme_pool(gems):
    evidence = read(REPO / 'docs/reference/wheel-of-destiny-testserver-20261113/new-supreme-mods.json')
    rows = evidence['new_mods']
    if [row['source_id'] for row in rows] != list(range(94, 114)):
        raise ValueError('TESTSERVER_SUPREME_POPULATION')
    labels = {
        'base_damage_bonus': 'Base Damage',
        'critical_extra_damage': 'Critical Extra Damage',
        'base_healing_bonus': 'Base Healing',
        'cooldown_reduction': 'Cooldown',
    }
    for row in rows:
        # Shield Slam still needs the equipment-attack Spell owner.
        if row['spell_name'] == 'Shield Slam':
            continue
        identifier, target, kind = row['source_id'], row['spell_name'], row['effect']
        values = row['grade_values']
        if len(values) != 4 or row['record_enabled'] != 1:
            raise ValueError(f'TESTSERVER_SUPREME_GRADES:{identifier}')
        cooldown = kind == 'cooldown_reduction'
        label = labels[kind]
        grades = []
        for grade, value in enumerate(values):
            effect = {'kind': kind, 'value': abs(value) if cooldown else value,
                      'unit': row['unit'], 'target': target}
            effects = [effect]
            text = f'{value:+g}{"s" if cooldown else "%"} {label}'
            if grade == 3:
                for extra in row['planner_grade_iv_crosscheck'].get('additional_effects', []):
                    if extra['effect'] != 'momentum_chance' or extra['unit'] != 'percent_points':
                        raise ValueError(f'TESTSERVER_SUPREME_ADDITIONAL_EFFECT:{identifier}')
                    effects.append({'kind': extra['effect'], 'value': extra['value'],
                                    'unit': extra['unit'], 'target': target})
                    text += f", {extra['value']:+g}% Momentum"
            grades.append({'grade': grade, 'reference_text': text, 'numeric_effects': effects})
        gems['catalogue']['supreme_mods'].append({
            'source_id': identifier, 'name': target, 'summary_name': target,
            'format': 'Seconds' if cooldown else 'PlusPercentWithUpToTwoFloatingpointsFromInt',
            'grades': grades, 'reference_summary': f'{"s" if cooldown else "+ %"} {label}',
            'icon': icon('supreme_mod', identifier),
        })
        gems['vocations'][row['vocation']]['supreme_mods'].append(identifier)


def apply_winter_wheel(wheel):
    # November 30 planner, SkillwheelPlanner.getSkillParameters(), all five vocations:
    # https://tibiawatch.com/wheel-planner-winter/r/20261130133334869/skillgrid.js
    # Public facts only. State-slot indices are one-based; saved investments keep their indices.
    for family in wheel['vocations'].values():
        slots = family['slots']
        for mastery, leech in [(9, 3), (17, 18), (20, 19), (28, 34)]:
            old = slots[mastery - 1]['conviction']
            if old['key'] not in ('life_leech', 'mana_leech'):
                raise ValueError(f'WINTER_WHEEL_LEECH:{mastery}')
            slots[leech - 1]['conviction'] = old
            slots[mastery - 1]['conviction'] = {
                **old, 'key': 'revelation_mastery', 'name': 'Revelation Mastery',
                'category': 'revelation_mastery', 'source_info_id': 46, 'native_value': 125,
                'unit': 'flat', 'reference_description': 'Adds 125 points towards the Revelation perk of this domain.',
                'icon': icon('conviction', 46),
            }
        for slot in slots:
            conviction = slot['conviction']
            if conviction['category'] == 'vessel_resonance':
                conviction.update(name='Gem Vessel', source_info_id=37, icon=icon('conviction', 37),
                                  reference_description='Opens a gem slot and adds 1 damage and healing.')
        for domain, nodes in family['resonance_slots'].items():
            family['resonance_slots'][domain] = [node for node in nodes
                                                  if slots[node - 1]['conviction']['category'] == 'vessel_resonance']


def exports():
    source = ROOT / 'samples/wheel-candidate.json'
    data = read(source)
    validate(data)
    validate_evidence(data, source.read_bytes())
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    header = {'revision': data['revision'], 'runtime_admitted': False,
              'source_candidate_sha256': digest}
    wheel = {'schema': 'OTERYN_WHEEL_DATA_IMPORT/v1', **header, 'data': {
        'progression': data['progression'], 'topology': data['topology'],
        'vocations': {v: {k: row for k, row in fields.items()
                         if k not in GEM_VOCATION_FIELDS}
                      for v, fields in data['vocations'].items()}}}
    gems = {'schema': 'OTERYN_GEM_DATA_IMPORT/v1', **header, 'data': {
        'vocations': {v: {k: fields[k] for k in GEM_VOCATION_FIELDS}
                      for v, fields in data['vocations'].items()},
        'catalogue': data['gems']}}
    # Lossless projection: every prepared gameplay datum is exported exactly once.
    restored = {v: {**wheel['data']['vocations'][v], **gems['data']['vocations'][v]}
                for v in data['vocations']}
    if restored != data['vocations'] or gems['data']['catalogue'] != data['gems']:
        raise ValueError('SERVER_IMPORT_PROJECTION')
    apply_winter_wheel(wheel['data'])
    extend_supreme_pool(gems['data'])
    result = {'wheel.json': encoded(wheel), 'gems.json': encoded(gems)}
    manifest = {'schema': 'OTERYN_WHEEL_GEM_DATA_MANIFEST/v1', **header,
        'source': source.relative_to(REPO).as_posix(),
        'files': {name: hashlib.sha256(value.encode()).hexdigest()
                  for name, value in result.items()},
        'coverage': {'vocations': 5, 'slots': 180, 'revelations': 20,
                     'basic_mods': 46, 'supreme_mods': len(gems['data']['catalogue']['supreme_mods'])},
        'pending_runtime': ['W-R/GEM-R admission and native effect bindings',
            'Character allocation, gems, grades, vessels and initial grant',
            'Atomic Atelier economy/items, crusher/drop/trade',
            'Protocol, client UI/icons and gameplay E2E',
            'Guiding Presence arithmetic and declared reveal-scope difference',
            'Architect decision synchronization: owner-confirmed Supreme III12M/15']}
    result['import-manifest.json'] = encoded(manifest)
    return result


def check_or_write(check=False):
    for name, value in exports().items():
        path = DIRECTORY / name
        if check:
            if not path.is_file() or path.read_bytes() != value.encode('utf-8'):
                raise ValueError('SERVER_IMPORT_DRIFT: ' + name)
        else:
            path.write_text(value, encoding='utf-8', newline='\n')


if __name__ == '__main__':
    check_or_write('--check' in sys.argv)
    print('PASS: server import, 5 vocations / 180 slots / 46 Basic / 112 Supreme; runtime inactive.')

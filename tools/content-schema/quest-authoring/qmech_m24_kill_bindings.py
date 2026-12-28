"""Bind M24's selected kill steps to native deaths without changing their chosen counts."""
from __future__ import annotations
import argparse
import hashlib
import json
from pathlib import Path
import quest_state_lowering as lowering

ROOT = Path(__file__).resolve().parents[3]
INPUT = 'content/quests/missions/quest-state-completion-candidate.json'
OUTPUT = 'content/quests/native-death-bindings/'
HERALD_INPUT = 'content/quests/definitions/quests-00200-00299.json'
HERALD_OUTPUT = 'qmech-m24-targuna-herald.json'
HERALD_QUEST = 'oteryn:quest.targuna_quest'
HERALD_PREFIX = 'oteryn:quest-transition/crystalserver/targuna/herald-death/'
TARGUNA = 'oteryn:quest-progress/crystalserver/quest/u15_24/targuna/'
TARGUNA_SOURCE = ('crystal:201189f871d23597b82caf88fd611454a2ddefb8:'
                  'data-global/scripts/quests/targuna/')
# The five Aragonia pirates that register TargunaPirateDeath in the source.
PIRATES = ('pirate_navigator', 'pirate_quartermaster', 'pirate_cook',
           'pirate_gunner', 'sea_captain')
PIRATES_REQUIRED = 20
TARGETS = {
    'oteryn:quest.a_piece_of_cake': ('qmech-m24-a_piece_of_cake.json', {'s2': 'cake_golem'}),
    'oteryn:quest.the_ancient_tombs_quest': ('qmech-m24-ancient_tombs.json', {
        's2': 'omruc', 's3': 'thalas', 's5': 'dipthrah', 's6': 'mahrdis',
        's8': 'vashresamun', 's10': 'morguthis', 's12': 'rahemos'}),
}

def generate(root: Path):
    raw = (root / INPUT).read_bytes()
    quests = {q['quest']: q for q in json.loads(raw)['quests']}
    outputs = {}
    for key, (filename, stages) in TARGETS.items():
        quest = quests[key]
        tracks = {t['key']: t for t in quest['tracks']}
        used = set()
        rules = []
        for transition in quest['transitions']:
            stage = transition.get('source', {}).get('chosen_stage', {})
            if stage.get('key') not in stages:
                continue
            if stage['kind'] != 'kill' or stage['count'] != (20 if stages[stage['key']] == 'cake_golem' else 1):
                raise ValueError('M24 must preserve the selected kill stage/count: ' + key)
            effects = []
            guards = []
            for effect in transition['effects']:
                track = effect['track']
                used.add(track)
                op = effect['from']['op'].lower()
                if op not in ('eq', 'lt', 'any') or effect['effect']['kind'] not in ('SET', 'ADD'):
                    raise ValueError('Unqualified M24 stage effect')
                comparison = {'kind': op}
                if op != 'any':
                    comparison['value'] = effect['from']['value']
                operation = effect['effect']['kind'].lower()
                effects.append({'track': track, 'default': tracks[track]['initial'],
                                'from': comparison, operation: effect['effect']['value']})
                if operation == 'set':
                    guards.append(track)
            rules.append({'creature': 'oteryn:creature.' + stages[stage['key']],
                          'transition': transition['key'], 'define_transition': True,
                          'room': None, 'effects': effects, 'epoch_tracks': guards,
                          'sources': quest['completion']['recipe_metadata']['source_refs'],
                          'chosen_stage': stage})
        if len(rules) != len(stages):
            raise ValueError('Missing selected M24 kill stages: ' + key)
        outputs[filename] = {'schema': 1, 'runtime_enabled': True, 'quest': key,
            'scope': {'basis': 'CHOSEN_OTERYN_APPROXIMATION',
                      'native_consumer': 'quest_batch3_c::capture -> quest_kills::settle',
                      'note': 'Only selected kill stages. Does not admit other stages, rewards, or the owner-unavailable Cake bridge.'},
            'inputs': [{'path': INPUT, 'sha256': hashlib.sha256(raw).hexdigest()}],
            'tracks': [{field: tracks[name][field] for field in ('key', 'initial', 'min', 'max')} for name in sorted(used)],
            'rules': rules}
    outputs[HERALD_OUTPUT] = targuna_binding(root)
    return outputs


def targuna_binding(root: Path):
    """The Herald's source-qualified branches plus the commander and pirate deaths."""
    document = herald_binding(root)
    lizard = TARGUNA + 'ancient_enemy/'
    treasure = TARGUNA + 'long_lost_treasure/'
    present = {row['definition']['identity']['key']: row['definition']
               for row in lowering.read(root, HERALD_INPUT)['records']}[HERALD_QUEST]
    lowered = lowering.lower_quest(present, lowering.owners([present]),
                                   lowering.mission_values([present]))
    tracks = {track['key']: track for track in lowered['tracks']}
    document['rules'] += [
        {'creature': 'oteryn:creature.lizard_commander',
         'transition': 'oteryn:quest-transition/crystalserver/targuna/lizard-commander-death',
         'define_transition': True, 'room': None, 'top_damage_party': True,
         'effects': [
             {'track': lizard + 'mission', 'default': 0,
              'from': {'kind': 'eq', 'value': 2}, 'set': 2},
             {'track': lizard + 'lizard_commander_killed', 'default': 0,
              'from': {'kind': 'ne', 'value': 1}, 'set': 1}],
         'sources': [TARGUNA_SOURCE + 'creaturescripts_lizard_commander.lua:6-14']},
        {'creature': 'oteryn:creature.' + PIRATES[0],
         'creature_aliases': ['oteryn:creature.' + name for name in PIRATES[1:]],
         'transition': 'oteryn:quest-transition/crystalserver/targuna/pirate-death',
         'define_transition': True, 'room': None, 'top_damage_party': True,
         'epoch_tracks': [treasure + 'mission'],
         'effects': [
             {'track': treasure + 'mission', 'default': 0,
              'from': {'kind': 'eq', 'value': 2}, 'set': 2},
             {'track': treasure + 'pirate_kill_count', 'default': 0,
              'from': {'kind': 'lt', 'value': PIRATES_REQUIRED}, 'add': 1}],
         'sources': [TARGUNA_SOURCE + 'creaturescripts_pirates.lua:9-25']}]
    used = {effect['track'] for rule in document['rules'] for effect in rule['effects']}
    document['tracks'] = [{field: tracks[name][field] for field in ('key', 'initial', 'min', 'max')}
                          for name in sorted(used)]
    document['scope']['note'] += (' The Lizard Commander and Aragonia pirate rules follow their'
                                  ' own onDeathForParty scripts.')
    return document


def herald_binding(root: Path):
    # Reuse the closed source witness qualification; do not duplicate or relax it.
    records = [row['definition'] for row in lowering.read(root, HERALD_INPUT)['records']
               if row['definition']['identity']['key'] == HERALD_QUEST]
    lowering.require(len(records) == 1, 'Herald source definition missing or duplicated')
    quests = [lowering.lower_quest(records[0], lowering.owners(records),
                                  lowering.mission_values(records))]
    lowering.append_source_herald_grouped_transitions(quests, records)
    lowering.validate(quests)
    quest = quests[0]
    transitions = [t for t in quest['transitions'] if t['key'].startswith(HERALD_PREFIX)]
    committed = [t for q in lowering.read(root, lowering.OUTPUT)['quests']
                 if q['quest'] == HERALD_QUEST for t in q['transitions']
                 if t['key'].startswith(HERALD_PREFIX)]
    lowering.require(transitions == committed, 'Herald grouped runtime payload drift')
    tracks = {track['key']: track for track in quest['tracks']}
    sources = [witness for progress in records[0]['source_data']['progress']
               for transition in progress['transitions']
               if transition['script'] == transitions[0]['source']['script']
               for witness in transition['source_occurrences']]
    used = set()
    rules = []
    for transition in transitions:
        effects = []
        for effect in transition['effects']:
            track = effect['track']
            used.add(track)
            effects.append({'track': track, 'default': tracks[track]['initial'],
                            'from': {'kind': effect['from']['op'].lower(),
                                     'value': effect['from']['value']},
                            effect['effect']['kind'].lower(): effect['effect']['value']})
        rules.append({'creature': 'oteryn:creature.herald_of_fire',
                      'transition': transition['key'], 'define_transition': False,
                      'room': None, 'top_damage_party': True, 'effects': effects,
                      'sources': sources})
    return {'schema': 1, 'runtime_enabled': True, 'quest': HERALD_QUEST,
            'scope': {'basis': 'QUALIFIED_SOURCE_ONDEATH',
                      'native_consumer': 'quest_batch3_c::capture -> quest_kills::settle',
                      'note': 'The present top-damage character and eligible shared-XP party members at death. Exact grouped writes and source witnesses come from quest_state_lowering.'},
            'inputs': [{'path': path, 'sha256': lowering.digest(root, path)}
                       for path in (HERALD_INPUT, lowering.TOOL, lowering.OUTPUT)],
            'tracks': [{field: tracks[name][field] for field in ('key', 'initial', 'min', 'max')}
                       for name in sorted(used)],
            'rules': rules}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    for name, value in generate(ROOT).items():
        target = ROOT / OUTPUT / name
        expected = (json.dumps(value, sort_keys=True, separators=(',', ':')) + '\n').encode()
        if args.check:
            if not target.is_file() or target.read_bytes() != expected:
                raise ValueError('Stale M24 death bindings: ' + name)
        else:
            target.write_bytes(expected)
    print('PASS M24: exact 20-Cake-Golem stage, seven pharaoh kill stages and qualified Herald death')

if __name__ == '__main__':
    main()

"""Generate Q115's retained lighthouse route and World reset rule."""
import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
DEFINITIONS = 'content/quests/definitions/quests-00200-00299.json'
BINDINGS = 'content/quests/authored-bindings/m01a-a-pirates-death-to-me.json'
SCHEDULE = 'content/encounters/world-changes/runtime.json'
QUEST = 'oteryn:quest.authored.a_pirate_s_death_to_me'
NPC = 'oteryn:npc.smaralda'
CHANGE = 'pirate_lighthouse'
TORCH = 'oteryn:quest-progress/authored/a_pirate_s_death_to_me/s1'
CAPTURES = 'oteryn:quest-progress/authored/a_pirate_s_death_to_me/captures'
LAST_CHECKPOINT = 'oteryn:quest-progress/authored/a_pirate_s_death_to_me/last_checkpoint'
SUPPLIED = 'oteryn:quest-progress/authored/a_pirate_s_death_to_me/supplied'
STARTER_SOURCES = [
    DEFINITIONS + ': chosen recipe s1',
    'https://tibia.fandom.com/index.php?curid=50861&oldid=1184996',
    'https://tibia.fandom.com/index.php?curid=50864&oldid=1050342',
]
ROUTE_SOURCES = [
    'https://www.tibiawiki.com.br/index.php?curid=2578&oldid=443762',
    'content/world/placements/region-z07-x125-y126.b3: retained lighthouse approach',
    'CHOSEN_OTERYN_APPROXIMATION: the crew patrols the lighthouse shore while the ship decks are unavailable.',
]
SCUM_SOURCE = 'crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/monster/event_creatures/spectral_scum.lua'


def stage(key, kind, callback, completes=False):
    return dict(key=key, completes=completes, trigger=dict(kind=kind, callback=callback))


def storage(track, minimum, maximum, value, **effect):
    return dict(track=track, minimum=minimum, maximum=maximum, set=value, **effect)


def dialogue(suffix, keyword, state, reply, sources):
    return dict(key=f'oteryn:quest-reward/native-talk/a-pirates-death-to-me/{suffix}',
                quest=QUEST, npc=NPC, keywords=[keyword], topic=0, next_topic=0,
                storage=state, take=[], give=None, outfit=None, achievement=None,
                reply=[reply], sources=sources)


def checkpoint(name, x, y, count, ordinal, recipe_source):
    return dict(key=f'oteryn:quest-callback/pirate-lighthouse/{name}', quest=QUEST,
                trigger='step_in', selector=dict(position=dict(x=x, y=y, floor=-7),
                appearance=None, unique=None, action=None, ordinal=0), lever=None,
                reversible=False, passages=[], teleport=None,
                storage=[storage(CAPTURES, count, count, count, preserve=True),
                         storage(LAST_CHECKPOINT, 0, 3, ordinal)],
                offerings=[], return_on_failure=False, failure_message=None,
                requires_world_admission=True, sources=ROUTE_SOURCES + [recipe_source])


def generate(root):
    index, recipe = next((index, row['definition']['recipe']) for index, row in
                         enumerate(json.loads((root / DEFINITIONS).read_text())['records'])
                         if row['definition']['identity']['key'] == QUEST)
    digest = hashlib.sha256(json.dumps(recipe, sort_keys=True, separators=(',', ':'),
                                       ensure_ascii=False).encode()).hexdigest()
    recipe_source = f'canonical:{DEFINITIONS}#/records/{index}/definition/recipe:sha256:{digest}'
    capture_step = next(step for step in recipe['stages'] if step['key'] == 's2')
    count = capture_step['count']
    # The canonical Scum Bag has no portable item policy; use the retained bag.
    bag = 'oteryn:item.tibia.i2853'
    starter = dialogue('s1', 'torch mark', [storage(TORCH, 0, 0, 1)],
                       'Your soul mark is Torch. Capture five spectral pirates, then board their vessel.',
                       STARTER_SOURCES)
    supplies = dialogue('supplies', 'scum bag', [
        storage(TORCH, 1, 1, 1, preserve=True), storage(SUPPLIED, 0, 0, 1),
    ], 'Keep this bag empty to capture the Spectral Scum. Once you have five, meet your crew on the path southwest of the lighthouse. Once the crew is together, check the west path, then the north path. Return to me with your crew report.', ROUTE_SOURCES)
    supplies['give'] = dict(item=bag, count=1, contents=[])
    capture = dialogue('capture', 'capture spectral scum', [
        storage(SUPPLIED, 1, 1, 1, preserve=True),
    ], 'A spirit is caught in the bag.', ROUTE_SOURCES + [SCUM_SOURCE])
    capture.update(carried_item=bag, creature_target='oteryn:creature.spectral_scum',
                   capture_creature=True, counter=dict(track=CAPTURES, maximum=count),
                   take=[dict(item=bag, count=1)], give=dict(item=bag, count=1, contents=[]))
    enrollment = checkpoint('rendezvous', 32233, 32292, count, 1, recipe_source)
    objectives = [
        checkpoint('west-watch', 32231, 32292, count, 2, recipe_source),
        checkpoint('north-watch', 32235, 32287, count, 3, recipe_source),
    ]
    reward = dialogue('report', 'crew report', [
        storage(CAPTURES, count, count, 0),
    ], 'The lighthouse approaches are clear. Take this share for your watch.', ROUTE_SOURCES)
    bag_reward = next(r for r in recipe['reward_intents'] if r['name'] == 'Pirate Bag')
    coins = next(r for r in recipe['reward_intents'] if r['name'] == 'Platinum Coin')
    reward.update(give=dict(item=bag_reward['item']['key'], count=bag_reward['count'],
                            contents=[dict(item=coins['item']['key'], count=coins['count'])]),
                  per_occurrence_mint=True)
    stages = [
        stage('s1', 'npc_dialogue', starter),
        stage('s2', 'npc_dialogue', supplies),
        stage('s2-capture', 'carried_use', capture),
        stage('s3', 'step_in', enrollment),
        stage('s4-west', 'step_in', objectives[0]),
        stage('s4-north', 'step_in', objectives[1]),
        stage('s5', 'npc_dialogue', reward, completes=True),
    ]
    tracks = [dict(key=key, initial=0, minimum=0, maximum=maximum)
              for key, maximum in [(TORCH, 1), (CAPTURES, count), (LAST_CHECKPOINT, 3), (SUPPLIED, 1)]]
    binding = dict(schema=1, quests=[dict(quest=QUEST, recipe_sha256=digest,
                    tracks=tracks, stages=stages, sources=STARTER_SOURCES)])
    rule = dict(key=CHANGE, schedule=dict(kind='cooperative', excluded_months=[3, 9, 10], weekday=5,
                first_day=18, last_day=23, scenario=dict(quest=QUEST, crew_size=4,
                preparation=[supplies['key'], capture['key']], enrollment=enrollment['key'],
                objectives=[callback['key'] for callback in objectives], reward=reward['key'])),
                sources=ROUTE_SOURCES)
    return binding, rule


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    binding, rule = generate(ROOT)
    runtime = json.loads((ROOT / SCHEDULE).read_text())
    runtime['changes'] = sorted([entry for entry in runtime['changes'] if entry['key'] != CHANGE]
                                + [rule], key=lambda entry: entry['key'])
    for relative, document in [(BINDINGS, binding), (SCHEDULE, runtime)]:
        path = ROOT / relative
        expected = json.dumps(document, indent=2, ensure_ascii=False) + '\n'
        if args.check:
            if path.read_text() != expected:
                raise ValueError(f'Stale Q115 generation: {relative}')
        else:
            path.write_text(expected)


if __name__ == '__main__':
    main()

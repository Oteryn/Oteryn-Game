"""Generate the source-backed Payback Time world callback."""
import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
WORLD = ROOT / 'content/quests/world-callbacks/wrath-payback.json'
DEATH = ROOT / 'content/quests/wrath-payback-death-objectives.json'
REPORT = ROOT / 'content/quests/npc-callbacks/wrath-payback.json'
CRYSTAL = '201189f871d23597b82caf88fd611454a2ddefb8'
CANARY = '47dfd51f45280a59a1d3e50ba7edd573d7234446'
LEVER_SHA = 'a6e07c8c4f510342eea75ceb309049d54d7f649a237e3626fb8e5aaacbf40aa3'
SCRIPT = 'scripts/quests/wrath_of_the_emperor/actions_mission11_payback_time_lever.lua'
DONOR = f'https://github.com/zimbadev/crystalserver/blob/{CRYSTAL}/data-global/'
QUEST = 'oteryn:quest.wrath_of_the_emperor_quest'
STAGE = 'oteryn:quest-progress/chosen/wrath/stage'
MISSION = 'oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission11'
FORMS = ['oteryn:creature.' + form for form in
         ('snake_god_essence', 'snake_thing', 'lizard_abomination', 'mutated_zalamon')]
ROOM_MIN = dict(x=33349, y=31396, floor=-10)
ROOM_MAX = dict(x=33369, y=31416, floor=-10)


def pos(x, y, z):
    return dict(x=x, y=y, floor=-z)


def build():
    def spawn(x, y, creature):
        return dict(position=pos(x, y, 10), creature='oteryn:creature.' + creature)

    def map_source(position):
        x, y, z = position
        path = f'content/world/placements/region-z{z:02}-x{x // 256}-y{y // 256}.b3'
        return f'{path}:sha256:{hashlib.sha256((ROOT / path).read_bytes()).hexdigest()}'

    def passage(name, position, appearance, destination, storage, source):
        return dict(
            key='oteryn:quest-callback/authored-wrath-payback-' + name,
            quest=QUEST, trigger='step_in',
            selector=dict(position=pos(*position), appearance=appearance, unique=None, action=None,
                          native=dict(position=pos(*position), ordinal=1, appearance=appearance)),
            lever=None, reversible=False, passages=[], teleport=pos(*destination),
            storage=storage, offerings=[], return_on_failure=False, failure_message=None,
            effects=dict(scripted_teleport=True),
            sources=['oteryn-authored:wrath-payback:retained-native-portals', DONOR + source,
                     map_source(position)],
        )

    lever = {
        'key': 'oteryn:quest-callback/authored-wrath-payback',
        'quest': QUEST,
        'trigger': 'use',
        # The retained map has a plain lever at the staging room door.
        'selector': dict(position=pos(33361, 31410, 9), ordinal=2,
                         appearance=2772, unique=None, action=None),
        'lever': [2772, 2773],
        'reversible': True,
        'passages': [],
        'teleport': None,
        'storage': [],
        'offerings': [],
        'return_on_failure': False,
        'failure_message': None,
        'effects': {'encounter': {
            'minimum_level': 0,
            'players': [],
            'room_min': ROOM_MIN,
            'room_max': ROOM_MAX,
            'monsters': [
                spawn(33355, 31403, 'plaguethrower'),
                spawn(33364, 31403, 'plaguethrower'),
                spawn(33355, 31410, 'plaguethrower'),
                spawn(33364, 31410, 'plaguethrower'),
                spawn(33365, 31407, 'snake_god_essence'),
            ],
            'group_lease': dict(
                staging_min=pos(33357, 31404, 9),
                staging_max=pos(33362, 31409, 9),
                arrival=pos(33359, 31406, 10),
                duration_ms=600_000,
                boss_forms=FORMS,
            ),
        }},
        'sources': [
            'oteryn-authored:wrath-payback:crystal-3198-native-placement',
            f'crystal:{CRYSTAL}:data-global/{SCRIPT}:sha256:{LEVER_SHA}',
            f'canary:{CANARY}:data-otservbr-global/{SCRIPT}:sha256:{LEVER_SHA}',
            DONOR + 'scripts/quests/wrath_of_the_emperor/creaturescripts_zalamon_kill.lua',
            map_source((33361, 31410, 9)),
        ],
    }
    crystal_gate = dict(track=STAGE, minimum=8, maximum=8, set=8, preserve=True)
    start_mission = dict(track=MISSION, minimum=-1, maximum=1, set=1)
    return dict(schema=1, callbacks=[
        passage('entrance', (33072, 31150, 15), 1949, (33361, 31397, 9),
                [crystal_gate, start_mission], 'npc/awareness_of_the_emperor.lua'),
        passage('exit', (33365, 31415, 10), 1949, (33071, 31152, 15), [],
                'scripts/quests/wrath_of_the_emperor/movements_teleports_access.lua'),
        lever,
    ])


def build_death_objectives():
    return dict(schema=1, objectives=[dict(
        key='oteryn:quest-death/authored-wrath-payback-zalamon', quest=QUEST, creature=FORMS[-1],
        stage=STAGE, stage_value=8, counter=MISSION, required=2,
        minimum=ROOM_MIN, maximum=ROOM_MAX,
        sources=['oteryn-authored:wrath-payback:terminal-kill-settlement',
                 DONOR + 'scripts/quests/wrath_of_the_emperor/creaturescripts_zalamon_kill.lua'],
    )])


def build_report():
    return dict(schema=1, callbacks=[dict(
        key='oteryn:quest-reward/chosen/wrath/payback-report',
        quest=QUEST, npc='oteryn:npc.awareness_of_the_emperor',
        keywords=['mission'], topic=0, next_topic=0,
        storage=[
            dict(track=MISSION, minimum=2, maximum=2, set=2, preserve=True),
            dict(track='oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/questline',
                 minimum=28, maximum=32, set=33),
        ],
        take=[], give=None, outfit=None, achievement=None,
        reply=['You have ended the threat. Speak to Magistrate Izsh in the ministry about your reward.'],
        sources=[DONOR + 'npc/awareness_of_the_emperor.lua#L77-L86'],
    )])


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    check = parser.parse_args().check
    for path, document in [(WORLD, build()), (DEATH, build_death_objectives()), (REPORT, build_report())]:
        payload = json.dumps(document, indent=2) + '\n'
        if check:
            if path.read_text() != payload:
                raise SystemExit(f'{path} differs from generated output')
        else:
            path.write_text(payload)

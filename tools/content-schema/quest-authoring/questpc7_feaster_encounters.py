"""Feaster source rooms, native death bindings and final return."""
import json
from pathlib import Path

from quest_native_witness import source_shard_digest
from questpc_native_anchors import NativeAnchors

ROOT = Path(__file__).resolve().parents[3]
QUEST = 'oteryn:quest.feaster_of_souls_quest'
PREFIX = 'oteryn:quest-callback/q115-feaster-'
TRACK = 'oteryn:quest-progress/questpc7/feaster/'
CRYSTAL = 'crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/'
DONOR = CRYSTAL + 'quests/feaster_of_souls/'
WIKI = 'https://www.tibiawiki.com.br/index.php?title=Feaster_of_Souls_Quest&oldid=421868'
ROOMS = {
    'unwelcome': ('The Unwelcome', [33735, 31537, 14], [33708, 31539, 14]),
    'dread-maiden': ('The Dread Maiden', [33738, 31506, 14], None),
    'fear-feaster': ('The Fear Feaster', [33733, 31471, 14], None),
    'pale-worm': ('The Pale Worm', [33771, 31504, 14], None),
}
ENTRANCE = ([32962, 31497, 7], [33647, 31438, 10])
PALE_GATE = [33570, 31444, 10]
PALE_ENTRY = [33781, 31504, 14]
LEVER = 8911


def pos(at):
    return dict(x=at[0], y=at[1], floor=-at[2])


def hold(track, minimum, maximum=None):
    return dict(track=TRACK + track, minimum=minimum,
                maximum=minimum if maximum is None else maximum, set=minimum, preserve=True)


def callback(name, trigger, at, appearance, source, **fields):
    return dict(key=PREFIX + name, quest=QUEST, trigger=trigger,
                selector=dict(position=pos(at), appearance=appearance, action=None, unique=None),
                lever=None, reversible=False, passages=[], teleport=None, storage=[], offerings=[],
                return_on_failure=False, failure_message=None, sources=[source, WIKI]) | fields


# The first donor Brain Head entry is retained as the single-player staging
# anchor. The proven room geometry keeps the eight authored Cerebellums.
BRAIN = (
    'brain-head', [31937, 32324, 10], 12355, [31963, 32324, 10], [31954, 32325, 10],
    [31945, 32318, 10], [31970, 32336, 10], [31971, 32325, 10], 300,
)
MINIS = (
    ('irgix', [33491, 31398, 8], 516, [33467, 31405, 8], [33467, 31399, 8],
     [33460, 31393, 8], [33474, 31408, 8], [33493, 31400, 8], 600),
    ('unaz', [33566, 31475, 8], 516, [33576, 31494, 8], [33565, 31496, 8],
     [33558, 31487, 8], [33582, 31499, 8], [33563, 31477, 8], 600),
    ('vok', [33509, 31450, 9], 516, [33508, 31494, 9], [33508, 31486, 9],
     [33501, 31483, 9], [33515, 31496, 9], [33509, 31451, 9], 600),
)
SOLO_CREATURES = {
    'brain-head': 'brain_head', 'irgix': 'irgix_the_flimsy',
    'unaz': 'unaz_the_mean', 'vok': 'vok_the_freakish',
}
CEREBELLUMS = [
    [x, y, 10] for x, y in
    ((31953, 32324), (31955, 32324), (31953, 32326), (31955, 32326),
     (31960, 32320), (31960, 32330), (31947, 32320), (31947, 32330))
]


def death_rule(key, creature, room, sources):
    return dict(
        creature=creature, transition='oteryn:quest-transition/native/feaster/' + key,
        encounter_source=PREFIX + key, room=room, define_transition=True, sources=sources,
        requires_damage=key != 'pale-worm',
        effects=[dict(track=TRACK + key, default=-1, **{'from': {'kind': 'eq', 'value': -1}}, set=1)],
    )


def solo_rooms(worlds, rules, anchors):
    for key, start, appearance, arrival, boss, low, high, exit, seconds in (BRAIN, *MINIS):
        brain = key == 'brain-head'
        source = DONOR + ('actions_portal_brain_head.lua:1-141' if brain
                          else 'actions_portal_minis_feaster.lua:1-106')
        creature = 'oteryn:creature.' + SOLO_CREATURES[key]
        anchors.require(pos(start), [appearance, 32176 if brain else 25047])
        monsters = [dict(position=pos(boss), creature=creature)]
        if brain:
            monsters.extend(dict(position=pos(at), creature='oteryn:creature.cerebellum')
                            for at in CEREBELLUMS)
        worlds.append(callback(
            key, 'step_in', start, appearance, source, return_on_failure=True,
            requires_world_admission=True,
            storage=[hold('programme', 6, 7),
                     dict(track=TRACK + key + '-entry', minimum=-1, maximum=0, set=0)]
            + ([] if brain else [hold('brain-head', 1)]),
            effects={'encounter': {
                'minimum_level': 250, 'players': [{'from': pos(start), 'to': pos(arrival)}],
                'monsters': monsters, 'room_min': pos(low), 'room_max': pos(high),
                'phase': {'room_deaths': dict(timeout_ms=seconds * 1000, after_kill_ms=60_000,
                                              exit=pos(exit))},
            }},
        ))
        rules.append(death_rule(key, creature, [*low[:2], *high[:2], -low[2]], [source, WIKI]))


FANDOM = 'https://tibia.fandom.com/?curid=89657&oldid=1153851'
CIRCUITS = {
    0: {
        'cemetery-quarter': ([32803, 31069, 7], [973]),
        'edron-crypt': ([32999, 31610, 11], [18616]),
        'shadow-tomb': ([33297, 32861, 13], [422, 1928]),
    },
    3: {
        'kilmaresh': ([33864, 31519, 8], [9848]),
        'lions-rock': ([33121, 32304, 8], [499, 6373]),
        'ramoa': ([31964, 32591, 10], [500, 4659, 4658, 4657, 4656]),
    },
}
REQUIREMENTS = dict(min_level=250, premium=True, completed_quests=[])


def advance(track, before, after):
    return dict(track=TRACK + track, minimum=before, maximum=before, set=after)


def circuit_done(stage):
    return [hold(site, 1) for site in CIRCUITS[stage]]


def chapter_worlds(anchors):
    for stage, sites in CIRCUITS.items():
        for site, (at, stack) in sites.items():
            anchors.require(pos(at), stack)
            yield callback(
                'bell-' + site, 'use', at, stack[-1], FANDOM,
                storage=[hold('chapter', stage), advance(site, -1, 1)],
                requirements=dict(REQUIREMENTS, owned_items=[dict(item='oteryn:item.tibia.i32582', count=1)]),
                success_message='The Death Knell rings out.',
            )
    loom = [31904, 32350, 9]
    anchors.require(pos(loom), [20374, 32588])
    yield callback(
        'loom', 'use', loom, 32588, FANDOM, requirements=REQUIREMENTS,
        storage=[hold('programme', 4, 6), advance('shroud', -1, 1)],
        item_on_target=dict(item='oteryn:item.tibia.i32587', count=1,
                            replacement=None, target_replacement=None),
        item_reward=dict(item='oteryn:item.tibia.i32585', count=1, contents=[]),
        success_message='You weave the glittering yarn into a burial shroud.',
    )


def chapter_dialogue():
    def talk(name, npc, word, topic, storage, text, take=None):
        row = dict(key='oteryn:quest-reward/questpc7-feaster-' + name,
                   quest=QUEST, npc='oteryn:npc.' + npc, keywords=[word],
                   topic=topic, next_topic=0, storage=storage,
                   take=take or [], give=None, outfit=None, achievement=None,
                   reply=[text], sources=[FANDOM])
        row.update(requirements=REQUIREMENTS)
        return row

    norbert, thaian = 'para_norbert', 'the_thaian'
    yield talk('netherworld', norbert, 'yes', 2,
               [hold('brain-head', 1), advance('chapter', -1, 0)],
               'Ring the Death Knell in the Edron Vampire Crypt, Cemetery Quarter and Shadow Tomb. Wear a burial shroud to enter the Netherworld.')
    yield talk('minis-report', norbert, 'mission', 0,
               [advance('chapter', 0, 1), *circuit_done(0), *(hold(k, 1) for k in SOLO_CREATURES)],
               'Ask Spectulus about the Thaian. Keep the three skull coins with you.')
    yield talk('spectulus', 'spectulus', 'the thaian', 0, [advance('chapter', 1, 2)],
               'Look for the Thaian in the tavern north of the mountain. Tell him what you need.')
    yield talk('third-circuit', thaian, 'yes', 2, [advance('chapter', 2, 3)],
               "Ring the Death Knell in the Kilmaresh Catacombs, under Ramoa and at Lion's Rock. Bring me three skull coins.")
    yield talk('coins', thaian, 'yes', 2, [advance('chapter', 3, 4), *circuit_done(3)],
               'Use the small sapphire to enter Barren Drift. Bring me 100 luminescent crystals.',
               [dict(item='oteryn:item.tibia.i32583', count=3)])
    yield talk('crystals', thaian, 'yes', 2, [advance('chapter', 4, 5)],
               'Return to the mine and search for the Raw Eye of the Chasm.',
               [dict(item='oteryn:item.tibia.i32567', count=100)])
    yield talk('thaian-report', 'spectulus', 'thaian', 0, [advance('chapter', 6, 7)],
               'You defeated the Thaian. Look for the entrance to Zarganash in Vengoth.')


def build(root):
    candidates = json.loads((root / 'content/encounters/bosses/crystal-lever-candidates.json').read_bytes())
    bosses = {row['boss_name']: row for row in candidates['records']}
    anchors = NativeAnchors(root)
    worlds, rules = [], []
    for key, (boss_name, lever, spawn) in ROOMS.items():
        boss = bosses[boss_name]
        anchors.require(pos(lever), [429, 2342, LEVER])
        monsters = [dict(position=pos(spawn or boss['boss_position']), creature=boss['creature_key'])]
        phase = dict(timeout_ms=boss['time_limit_seconds'] * 1000,
                     after_kill_ms=boss['after_kill_seconds'] * 1000,
                     exit=pos(boss['exit_position']))
        sources = [CRYSTAL.removesuffix('data-global/scripts/') + boss['path'] + ':1-44', WIKI]
        if key == 'unwelcome':
            monsters.append(dict(position=pos([33705, 31539, 14]), creature='oteryn:creature.brother_worm'))
            phase['linked_spawn_after_ms'] = 20_000
            sources.append(DONOR + 'creaturescripts_brother_worm_death.lua:3-28')
        if key == 'pale-worm':
            sources.append(DONOR + 'creaturescripts_pale_worm_death.lua:1-26')
        players = [
            {'from': pos(start), 'to': pos(end)}
            for start, end in zip(boss['lever_positions'], boss['entry_positions'], strict=True)
        ]
        worlds.append(callback(
            key, 'use', lever, LEVER, sources[0], sources=sources,
            effects={'encounter': {
                'minimum_level': boss['minimum_level'], 'players': players, 'monsters': monsters,
                'room_min': pos(boss['zone_from']), 'room_max': pos(boss['zone_to']),
                'phase': {'room_deaths': phase},
            }},
        ))
        room = [*boss['zone_from'][:2], *boss['zone_to'][:2], -boss['zone_from'][2]]
        if key == 'pale-worm':
            # Crystal selects every player in the same-floor square around the boss.
            room = [33794, 31493, 33816, 31515, -14]
        rules.append(death_rule(key, boss['creature_key'], room, sources))
        if key == 'pale-worm':
            rules[-1]['base_outfit'] = 'oteryn:outfit.poltergeist/quest-grant/0'
            rules[-1]['achievement'] = 'oteryn:achievement/beyonder'

    solo_rooms(worlds, rules, anchors)
    path = 'content/quests/definitions/quests-00100-00199.json'
    shard = (root / path).read_bytes()
    index = next(i for i, row in enumerate(json.loads(shard)['records'])
                 if row['definition']['identity']['key'] == QUEST)
    canonical = f'canonical:{path}:1#/records/{index}/definition:sha256:{source_shard_digest(shard)}'
    for row in chapter_worlds(anchors):
        row['sources'].insert(0, canonical)
        worlds.append(row)
    rules.append(dict(
        creature='oteryn:creature.thaian', transition='oteryn:quest-transition/native/feaster-thaian',
        room=None, define_transition=True, requires_damage=True, sources=[FANDOM],
        effects=[dict(track=TRACK + 'chapter', default=-1, **{'from': {'kind': 'eq', 'value': 5}}, set=6)],
    ))
    netherworld_clears = [hold(key, 1) for key in SOLO_CREATURES]
    for start, appearance, line in ((ENTRANCE[0], 977, 2), ([32963, 31497, 7], 976, 3)):
        anchors.require(pos(start), [appearance])
        worlds.append(callback(
            'zarganash-' + str(start[0]), 'step_in', start, appearance,
            DONOR + f'actions_entrances.lua:{line}', teleport=pos(ENTRANCE[1]),
            minimum_level=250, return_on_failure=True,
        ))
    for start, appearance in (([32883, 32518, 7], 1020), ([32884, 32518, 7], 1020)):
        worlds.append(callback(
            'netherworld-' + str(start[0]), 'step_in', start, appearance,
            DONOR + 'actions_entrances.lua:4-5', teleport=pos([33613, 31415, 8]),
            storage=[hold('brain-head', 1), hold('chapter', 0, 7), *circuit_done(0)],
            step_requirements=dict(equipped=dict(slot='armor', items=['oteryn:item.tibia.i32585'])),
            sources=[DONOR + 'actions_entrances.lua:4-5', WIKI, FANDOM],
            minimum_level=250, return_on_failure=True,
        ))
    # Crystal registers the action against the tile. Select its visible rock
    # rather than binding the ground or unrelated objects in the same stack.
    for name, at, stack, target in (
        ('barren-entry', [33221, 31703, 7], [4405, 4541, 4463, 32571], [33876, 31884, 8]),
        ('barren-exit', [33876, 31883, 8], [27487, 28907], [33220, 31704, 7]),
    ):
        anchors.require(pos(at), stack)
        worlds.append(callback(name, 'use', at, stack[-1], DONOR + 'actions_rock_entrance.lua:1-20',
                               teleport=pos(target)))
        if name == 'barren-entry':
            worlds[-1]['storage'] = [dict(track=TRACK + 'chapter', minimum=4, maximum=7, set=4, read_only=True)]
            worlds[-1]['sources'].append(FANDOM)
    anchors.require(pos(PALE_GATE), [32689, 32374, 32373, 1949])
    worlds.append(callback(
        'pale-gate', 'step_in', PALE_GATE, 32689, DONOR + 'actions_portal_pale_worm.lua:1-29',
        storage=[hold(key, 1) for key in ('unwelcome', 'dread-maiden', 'fear-feaster')],
        # The tile's own i1949 teleport; the gate owns the step and lands there.
        teleport=pos(PALE_ENTRY),
        return_on_failure=True, failure_message='Defeat the three Zarganash bosses first.',
    ))
    report = dict(
        key='oteryn:quest-reward/questpc7-feaster-report', quest=QUEST,
        npc='oteryn:npc.para_norbert', keywords=['pale worm'], topic=0, next_topic=0, completes=True,
        storage=[dict(track=TRACK + 'programme', minimum=6, maximum=6, set=7),
                 hold('chapter', 7), *netherworld_clears, *(hold(key, 1) for key in ROOMS)],
        take=[], give=None, outfit=None, achievement=None,
        reply=['You have defeated the Pale Worm and completed the investigation.'],
        requirements=dict(min_level=250, premium=True, completed_quests=[]), sources=[WIKI, FANDOM],
    )
    bindings = dict(schema=1, runtime_enabled=True, quest=QUEST, rules=rules, tracks=[
        dict(key=TRACK + key, initial=-1, min=-1, max=1) for key in (*ROOMS, *SOLO_CREATURES)
    ])
    bindings['tracks'].append(dict(key=TRACK + 'chapter', initial=-1, min=-1, max=7))
    return worlds, report, bindings


def outputs(root):
    worlds, _, bindings = build(root)
    return {
        'content/quests/native-death-bindings/q115-feaster.json': bindings,
        'content/quests/world-callbacks/q115-feaster.json': dict(schema=1, callbacks=worlds),
    }


if __name__ == '__main__':
    for path, data in outputs(ROOT).items():
        (ROOT / path).write_text(json.dumps(data, indent=2) + '\n')

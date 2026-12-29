"""Generate the Demon Oak callbacks from the pinned encounter and reward evidence."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = 'oteryn:quest.demon_oak'
PREFIX = 'oteryn:quest-progress/quest/u8_2/the_demon_oak/'
SOURCE = 'crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/demon_oak/'
QUEST_PAGE = 'https://tibia.fandom.com/wiki/The_Demon_Oak_Quest'
SPOILER = QUEST_PAGE + '/Spoiler'
STATIONS = {
    914: ('bird', ['lich'] * 3, ['dark_torturer', 'blightwalker']),
    915: ('left', ['braindeath'] * 3 + ['bonebeast'], ['betrayed_wraith'] * 2),
    916: ('right', ['banshee'] * 3, ['grim_reaper']),
    917: ('face', ['giant_spider', 'giant_spider', 'lich'],
          ['undead_dragon', 'hand_of_cursed_fate']),
}
LURE = [
    'Release me and you will be rewarded greatefully!',
    'What is this? Demon Legs lying here? Someone might have lost them!',
    "I'm trapped, come here and free me fast!!",
    'I can bring your beloved back from the dead, just release me!',
    'What a nice shiny golden armor. Come to me and you can have it!',
    'Find a way in here and release me! Pleeeease hurry!',
    'You can have my demon set, if you help me get out of here!',
]
ENTRANCE = ['I AWAITED YOU! COME HERE AND GET YOUR REWARD!']
CRIES = [
    'MY ROOTS ARE SHARP AS A SCYTHE! FEEL IT?!?',
    'CURSE YOU!',
    'RISE, MINIONS, RISE FROM THE DEAD!!!!',
    'AHHHH! YOUR BLOOD MAKES ME STRONG!',
    'GET THE BONES, HELLHOUND! GET THEM!!',
    'GET THERE WHERE I CAN REACH YOU!!!',
    'ETERNAL PAIN AWAITS YOU! NICE REWARD, HUH?!?!',
    'YOU ARE GOING TO PAY FOR EACH HIT WITH DECADES OF TORTURE!!',
    'ARGG! TORTURE IT!! KILL IT SLOWLY MY MINION!!',
]
FINAL = ['HOW IS THAT POSSIBLE?!? MY MASTER WILL CRUSH YOU!! AHRRGGG!']
CAP = 10
CRYSTAL = SOURCE.split('data-global/')[0]
SQUARES = [(32713, 32339), (32706, 32342), (32702, 32350),
           (32716, 32360), (32729, 32344)]
STATION_POSITIONS = {
    914: (32716, 32349, 1), 915: (32714, 32351, 2),
    916: (32718, 32351, 1), 917: (32716, 32352, 1),
}


def pos(x, y, floor=-7):
    return dict(x=x, y=y, floor=floor)


def state(name, minimum, maximum=None, **effects):
    return dict(track=PREFIX + name, minimum=minimum,
                maximum=minimum if maximum is None else maximum,
                set=effects.pop('set', minimum), **effects)


def bind(selector, position, ordinal, appearance):
    selector['native'] = dict(position=position, ordinal=ordinal, appearance=appearance)


def row(name, span, *, appearance=None, unique=None, trigger='use', **values):
    selector = dict(position=None, unique=unique, action=None, appearance=appearance)
    if appearance in STATION_POSITIONS:
        x, y, ordinal = STATION_POSITIONS[appearance]
        bind(selector, pos(x, y), ordinal, appearance)
    return dict(key=f'oteryn:quest-callback/demon-oak/{name}', quest=QUEST,
                selector=selector,
                trigger=trigger, lever=None, reversible=False, passages=[], teleport=None,
                storage=[], offerings=[], item_on_target=None, requires_world_admission=True,
                return_on_failure=False, failure_message=None, sources=[SOURCE + span]) | values


def callbacks():
    arena = dict(minimum=pos(32707, 32345), maximum=pos(32725, 32357))
    pads = [pos(x, y) for x, y in [(32714, 32348), (32712, 32349), (32711, 32351),
                                   (32713, 32354), (32716, 32354), (32719, 32354),
                                   (32721, 32351), (32719, 32348)]]
    kick = pos(32716, 32340)
    voice = pos(32716, 32349)
    entrance = arena | dict(entrance=True, cries=dict(at=voice, lines=ENTRANCE),
                            lure=dict(at=voice, lines=LURE, every_ms=15000))
    entry = row('enter', 'movements_entrance.lua:3-42', unique=9000, trigger='step_in',
              minimum_level=120, return_on_failure=True, failure_teleport=kick,
              teleport=pos(32716, 32347), effects=dict(wave=entrance), requires_premium=True,
              storage=[state('done', -1, 0, preserve=True),
                       state('progress', 1, 2, set=1, at_least=True)])
    bind(entry['selector'], pos(32716, 32344), 0, 918)
    entry['sources'].append(CRYSTAL + 'data-global/startup/tables/item.lua:4489-4493')
    entry['sources'].extend([QUEST_PAGE, SOURCE + 'globalevents_demon_oak_voices.lua:1-38'])
    yield entry
    # The first visit consumes the icon atomically with the stage. Re-entry keeps
    # the axe stage and does not consume another icon or repeat the discovery.
    yield entry | dict(
        key='oteryn:quest-callback/demon-oak/enter-first',
        storage=[state('done', -1, 0, preserve=True), state('progress', -1, 0, set=1)],
        item_on_target=dict(item='oteryn:item.tibia.i9388', count=1, replacement=None,
                            target_replacement=None, on_step=True),
        success_message="It seems that you have discovered an 'Ultimate Challenge'",
        sources=[*entry['sources'], SPOILER])
    tool = dict(item='oteryn:item.tibia.i919', count=1, replacement=None,
                target_replacement=None, reusable=True, selected_instance=True)
    names = [name for name, _, _ in STATIONS.values()]
    for appearance, (name, fifth, tenth) in STATIONS.items():
        def cut(label, gate, monsters, other_gates=(), chance=None):
            wave = arena | dict(positions=pads, monsters=['oteryn:creature.' + m for m in monsters],
                                earth_damage=[300, 300], hit_effect=1)
            if chance is not None:
                wave['chance_percent'] = chance
            wave['cries'] = dict(at=voice, lines=FINAL if label == 'final-cut' else CRIES,
                                 blow='-krrrrak-')
            activation = ({key: gate[key] for key in ('track', 'minimum', 'maximum')}
                          if 'add' in gate else None)
            key = f'begin-cut/{name}' if label == 'early' else f'{name}/{label}'
            result = row(key, 'actions_demon_oak.lua:62-126', appearance=appearance,
                       storage=[state('done', -1, 0, preserve=True), state('progress', 2, preserve=True),
                                gate, *other_gates], activation=activation,
                       track_initials={PREFIX + name: 0}, item_on_target=tool,
                       effects=dict(wave=wave))
            result['sources'].append(SPOILER)
            return result
        yield cut('early', state(name, 0, 3, add=1, set=4), ['bonebeast'] * 4, chance=11)
        yield cut('fifth', state(name, 4, set=5), fifth)
        yield cut('late', state(name, 5, 8, add=1, set=9), ['bonebeast'] * 4, chance=11)
        finished = []
        for other in (other for other in names if other != name):
            # The first unfinished target partitions the ordinary tenth cuts.
            yield cut(f'tenth-before-{other}', state(name, CAP - 1, set=CAP), tenth,
                      [*finished, state(other, 0, CAP - 1, preserve=True)])
            finished.append(state(other, CAP, preserve=True))
        yield cut('final-cut', state(name, CAP - 1, set=CAP), ['demon'], finished)
        clear = row(f'{name}/clear', 'actions_demon_oak.lua:71-90', appearance=appearance,
                  storage=[state('done', -1, 0, set=1), state('progress', 2, set=3),
                           *(state(target, CAP, preserve=True) for target in names)],
                  item_on_target=tool, teleport=kick, effects=dict(wave=arena),
                  success_message='Return to Oldrak and tell him the Demon Oak has fallen.')
        clear['sources'].append('https://tibia.fandom.com/wiki/Herbicide')
        clear['achievements'] = ['oteryn:achievement/herbicide']
        yield clear
    for unique, item in enumerate([3389, 8077, 14768, 14769], start=1002):
        chest = row(f'chest-{unique}', 'actions_demon_oak_chest.lua:1-24', unique=unique,
                  storage=[state('done', 2, set=3)], completes=True,
                  item_reward=dict(item=f'oteryn:item.tibia.i{item}', count=1, contents=[]))
        bind(chest['selector'], pos(32710 + 2 * (unique - 1002), 32393, -8), 2, 2472)
        chest['sources'].append(CRYSTAL + 'data-global/startup/tables/chest.lua:202-221')
        yield chest


def bind_existing_routes():
    path = ROOT / 'content/quests/world-callbacks.json'
    original = path.read_text()
    document = json.loads(original)
    for row in document['callbacks']:
        key = row['key']
        if key.endswith('/demon-oak-reward-grave'):
            bind(row['selector'], pos(32710, 32398), 1, 1979)
            citation = CRYSTAL + 'data-global/startup/tables/item.lua:3784-3788'
        elif '/demon-oak-square-' in key:
            x, y = SQUARES[int(key.rsplit('-', 1)[1]) - 1]
            bind(row['selector'], pos(x, y), 0, 4521)
            citation = CRYSTAL + 'data-global/startup/tables/tile.lua:2092-2116'
        else:
            continue
        if citation not in row['sources']:
            row['sources'].append(citation)
    if document != json.loads(original):
        path.write_text(json.dumps(document, ensure_ascii=False, indent=2) + '\n')



if __name__ == '__main__':
    bind_existing_routes()
    path = ROOT / 'content/quests/world-callbacks/demon-oak.json'
    rows = sorted(callbacks(), key=lambda entry: entry['key'])
    encoded = ',\n'.join('    ' + json.dumps(row, separators=(',', ':')) for row in rows)
    path.write_text('{\n  "schema": 1,\n  "callbacks": [\n' + encoded + '\n  ]\n}\n')

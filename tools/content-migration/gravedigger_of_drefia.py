"""Lower source-backed Drefia interactions into the existing quest callback catalogues."""

import argparse
import json
from pathlib import Path

from quests_2_content import CALLBACK_INPUTS, ROOT, outputs as world_outputs

QUEST = 'oteryn:quest.the_gravedigger_of_drefia_quest'
PIN = '201189f871d23597b82caf88fd611454a2ddefb8'
CANARY = '47dfd51f45280a59a1d3e50ba7edd573d7234446'
OMRABAS = 'omrabas'
SLUG = 'gravedigger-of-drefia'
WORLD = f'{CALLBACK_INPUTS}/{QUEST.split(".")[1]}.json'


def track(stage):
    name = f'mission{stage:02}' if isinstance(stage, int) else stage
    return f'oteryn:quest-progress/quest/u10_10/the_gravedigger_of_drefia/{name}'


def guard(stage, value=1, *, preserve=True):
    return dict(track=track(stage), minimum=value, maximum=value, set=value, preserve=preserve)


def pending(stage, after=1):
    return dict(track=track(stage), minimum=-1, maximum=0, set=after)


def progress(before, after):
    return ([guard(before)] if before is not None else []) + [pending(after)]


def amount(item, count=1):
    return dict(item=f'oteryn:item.tibia.i{item}', count=count)


def scene(script):
    return f'data-global/scripts/quests/the_gravedigger_of_drefia/{script}.lua'


def source(path, lines):
    return f'crystal:{PIN}:{path}:{lines}'


def write(path, data, check):
    text = json.dumps(data, ensure_ascii=False, indent=2) + '\n'
    if check:
        if path.read_text() != text:
            raise SystemExit(f'DREFIA_CONTENT_DRIFT: {path.relative_to(ROOT)}')
    else:
        path.write_text(text)


def npc_content(root):
    capture = json.loads((root / 'content/dialogues/quests-2/emperor-donor-dialogues.json').read_bytes())
    replies = {npc['npc']: {row['line']: row['literal_messages'] for row in npc['replies']}
               for npc in capture['npcs']}
    offers, callbacks = [], []

    def offer(before, after, line, next_topic, *, keywords=('mission',), topic=0, npc=OMRABAS):
        storage = [guard(before)] if before is not None else []
        storage.append(dict(pending(after), set=0))
        offers.append(dict(npc=f'oteryn:npc.{npc}', keywords=keywords, topic=topic,
                           any_topic=topic == 0, next_topic=next_topic, storage=storage,
                           reply=replies[npc][line]))

    def exchange(before, after, line, *, keywords=('mission',), topic=0, next_topic=0,
                 take=(), give=(), failure=None, npc=OMRABAS, completes=False, **fields):
        storage = progress(before, after)
        if before == 'mission71':
            storage[0] = guard(before, 2)
        reply = replies[npc][line]
        assert reply, (npc, line)
        rows = [amount(*item) for item in give]
        reward = dict(rows[0], contents=[], additional=rows[1:]) if rows else None
        callback = dict(key=f'oteryn:quest-reward/{SLUG}/{track(after).rsplit("/", 1)[1]}',
                        quest=QUEST, npc=f'oteryn:npc.{npc}', keywords=keywords, topic=topic,
                        next_topic=next_topic, storage=storage, take=[amount(*item) for item in take],
                        give=reward, outfit=None, achievement=None, reply=reply,
                        sources=[source(f'data-global/npc/{npc}.lua', line)], **fields)
        if failure:
            callback['failure_reply'] = replies[npc][failure]
        if completes:
            callback['completes'] = True
        callbacks.append(callback)

    # Omrabas's ingredient chain. Topics require a fresh offer before each hand-in.
    offer(None, 1, 67, 1)
    exchange(None, 1, 233, keywords=('yes',), topic=1, minimum_level=50, requires_premium=True)
    offer(1, 2, 71, 2)
    exchange(1, 2, 242, keywords=('yes',), topic=2, take=((11467, 2),), failure=245)
    exchange(2, 3, 74)
    offer(3, 4, 77, 3)
    exchange(3, 4, 250, keywords=('yes',), topic=3, take=((9647, 2),), failure=254)
    exchange(4, 5, 81)
    offer(6, 7, 87, 4)
    exchange(6, 7, 259, keywords=('yes', 'give'), topic=4, take=((19077, 1),), failure=263)
    exchange(7, 8, 94)
    offer(9, 10, 99, 5)
    exchange(9, 10, 268, keywords=('yes',), topic=5, take=((19078, 1),), failure=272)
    exchange(10, 11, 104, give=((19085, 1),))
    offer(12, 13, 109, 6)
    exchange(12, 13, 278, keywords=('yes',), topic=6, take=((19086, 1),), failure=284)
    offer(13, 14, 112, 7)
    exchange(13, 14, 424, keywords=('undertake',), topic=7)
    exchange(15, 16, 121)
    exchange(16, 17, 124, keywords=('mission', 'ready'))
    offer(17, 18, 132, 8)
    exchange(17, 18, 441, keywords=('problem',), topic=8, give=((19090, 3),))
    exchange(20, 21, 139)
    exchange(21, 22, 145, keywords=('mission', 'blood'))
    exchange(22, 23, 288, keywords=('yes',))
    exchange(25, 26, 152, next_topic=9)
    exchange(26, 27, 296, keywords=('yes',), topic=9)
    exchange(29, 30, 158)
    exchange(30, 31, 455, keywords=('proceed',), give=((19132, 1), (19166, 1)))
    exchange(33, 34, 165)
    offer(34, 35, 464, 10, keywords=('scroll',))
    exchange(34, 35, 306, keywords=('yes',), topic=10)

    # The scroll hand-offs and final ritual reward.
    for stage, topic, ask, hand_in, follow, tell, give in (
        (42, 11, 170, 314, 44, 173, ()),
        (50, 12, 180, 330, 52, 183, ((19173, 1),)),
        (57, 13, 191, 348, 59, 196, ((19148, 1),)),
    ):
        offer(stage, stage + 1, ask, topic, keywords=('scroll', 'mission'))
        exchange(stage, stage + 1, hand_in, keywords=('yes',), topic=topic,
                 take=((18933, 1),), failure=318)
        exchange(stage + 1, follow, tell, keywords=('mission', 'scroll', 'next', 'yes'), give=give)
    offer(68, 69, 494, 15, keywords=('scroll',))
    exchange(68, 69, 368, keywords=('yes',), topic=15, take=((18933, 1),), next_topic=17, failure=375)
    exchange(69, 70, 379, keywords=('yes',), topic=17)
    offer('mission71', 72, 497, 18, keywords=('scroll',))
    offers[-1]['storage'][0] = guard('mission71', 2)
    exchange('mission71', 72, 391, keywords=('yes',), topic=18, take=((18933, 1),), failure=398)
    offer(72, 73, 218, 16)
    exchange(72, 73, 528, keywords=('restore',), topic=16, take=((19158, 1),), next_topic=19, failure=536)
    exchange(73, 74, 402, keywords=('yes',), topic=19, give=((18934, 1), (19160, 1)))
    exchange(75, 76, 221, give=((19136, 1),), completes=True)

    callbacks.append(dict(key=f'oteryn:quest-reward/{SLUG}/capture-snake', quest=QUEST,
                          npc='oteryn:npc.omrabas', keywords=['intestines'], topic=0, next_topic=0,
                          carried_item=amount(19085)['item'], creature_target='oteryn:creature.snake',
                          capture_creature=True, storage=progress(11, 12), take=[amount(19085)],
                          give=amount(19086), outfit=None, achievement=None,
                          reply=['Done! Report back to Omrabas.'],
                          sources=[source(scene('actions_flask'), '3-19')]))
    tomruk = 'tomruk_the_ruddy'
    for before, response, request, accept, payment, reward in (
        (35, 1, 66, 74, (), ((19100, 2),)),
        (37, 2, 84, 88, ((19101, 1), (19102, 1)), ((19133, 1),)),
        (40, 3, 103, 106, (), ()),
        (41, 4, 115, 118, (), ((18933, 1),)),
    ):
        offer(before, before + 1, request, response, keywords=('scroll', 'mission'), npc=tomruk)
        exchange(before, before + 1, accept, keywords=('yes',), topic=response,
                 take=payment, give=reward, npc=tomruk)

    offer(44, 45, 66, 1, keywords=('scroll', 'mission'), npc='oblivion')
    exchange(44, 45, 69, keywords=('yes',), topic=1, npc='oblivion')
    offer(48, 49, 78, 2, keywords=('scroll', 'mission'), npc='oblivion')
    for topic, line, keyword in ((2, 81, 'yes'), (3, 84, 'bronze'), (4, 87, 'floating')):
        offer(48, 49, line, topic + 1, keywords=(keyword,), topic=topic, npc='oblivion')
    exchange(48, 49, 90, keywords=('takesha antishu',), topic=5, npc='oblivion')

    elyen = 'elyen_ravenlock'
    offer(60, 61, 65, 1, keywords=('scroll', 'mission'), npc=elyen)
    offer(60, 61, 68, 2, keywords=('yes',), topic=1, npc=elyen)
    offer(60, 61, 72, 3, keywords=('artefact', 'yes'), topic=2, npc=elyen)
    exchange(60, 61, 79, keywords=('agreed', 'yes'), topic=3, npc=elyen, give=((18932, 1),))
    offer(66, 67, 89, 4, npc=elyen)
    exchange(66, 67, 92, keywords=('yes',), topic=4, npc=elyen, take=((18932, 1),))

    offer(70, 'mission71', 66, 1, keywords=('magic',), npc='zarifan')
    offer(70, 'mission71', 69, 2, keywords=('friendship',), topic=1, npc='zarifan')
    offer(70, 'mission71', 72, 3, keywords=('lives',), topic=2, npc='zarifan')
    exchange(70, 'mission71', 75, keywords=('forever',), topic=3, npc='zarifan')
    callbacks.append(dict(key=f'oteryn:quest-reward/{SLUG}/wear-cape', quest=QUEST,
                          npc='oteryn:npc.omrabas', keywords=['cape'], topic=0, next_topic=0,
                          carried_item=amount(19148)['item'],
                          storage=progress(59, 60), take=[amount(19148)], give=None,
                          outfit=None, achievement=None, reply=['You now look like a Necromancer.'],
                          sources=[source(scene('actions_cape'), '1-13')]))
    return offers, callbacks


def world_content():
    rows = []

    def callback(name, action, script, storage, *, trigger='use', appearance=None, **fields):
        row = dict(key=f'oteryn:quest-callback/gravedigger-{name}', quest=QUEST, trigger=trigger,
                   selector=dict(position=None, unique=None, action=action, appearance=appearance),
                   lever=None, reversible=False, passages=[], teleport=None, storage=storage,
                   offerings=[], item_on_target=None, return_on_failure=False, failure_message=None,
                   sources=[source(scene(script), '1')])
        row.update(fields)
        rows.append(row)
        return row

    def tool(item, *, replacement=None, reusable=False):
        return dict(amount(item), replacement=amount(replacement)['item'] if replacement else None,
                    target_replacement=None, selected_instance=True, reusable=reusable)

    callback('amphora', 4630, 'actions_amforas', progress(5, 6),
             appearance=19075, requires_world_admission=True,
             failure_message="You've already got your heart",
             effects=dict(item_reward=amount(19077),
                          reward_chance=dict(numerator=1, denominator=30,
                                             success_effect=36, retry_effect=3,
                                             success_speech="You've got an amazing heart!",
                                             retry_speech='Keep it trying!')),
             sources=[source(scene('actions_amforas'), '2-21'),
                      f'canary:{CANARY}:data-otservbr-global/{scene("actions_amforas").removeprefix("data-global/")}:2-21',
                      source('data-global/startup/tables/item.lua', '672-681'),
                      'https://www.tibiawiki.com.br/index.php?oldid=424657'])
    for name, aid, before, after, x, y, floor, fail_x, fail_y in (
        ('amphora-access', 4530, 5, 6, 32987, 32401, -9, 32988, 32397),
        ('brain-access', 4532, 8, 9, 33022, 32334, -10, 33022, 32338),
    ):
        read = [{**s, 'read_only': True, 'preserve': False} for s in progress(before, after)]
        for s in read:
            s['set'] = s['minimum']
        callback(name, aid, 'movements_teleport', read, trigger='step_in', appearance=1949,
                 teleport=dict(x=x, y=y, floor=floor), return_on_failure=True,
                 failure_teleport=dict(x=fail_x, y=fail_y, floor=floor))
    callback('brain-heater', 4631, 'actions_brain', progress(8, 9),
             requires_world_admission=True,
             offerings=[dict(position=dict(x=x, y=32332, floor=-10), **amount(9659))
                        for x in (33020, 33025)],
             sources=[source(scene('actions_brain'), '3-15')],
             effects=dict(item_reward=amount(19078)),
             failure_message='No brains', success_message='<brzzl> <frzzp> <fsssh>')
    callback('hallow-bone', 4633, 'actions_bones', progress(17, 19),
             requires_world_admission=True, item_on_target=tool(19090, replacement=19089))
    callback('blood-tincture', 4635, 'actions_tincture', progress(23, 24),
             requires_world_admission=True, item_on_target=tool(18928))
    callback('burn-chalk', 4637, 'actions_chalk', progress(27, 28),
             requires_world_admission=True, item_on_target=tool(18930, replacement=19129))
    callback('read-candle-parchment', 4640, 'actions_candles', progress(31, 32),
             requires_world_admission=True, item_on_target=tool(19132),
             effects=dict(item_reward=amount(18931, 3)))
    callback('copper-key', 4661, 'actions_key2', progress(52, 53),
             requires_world_admission=True, item_on_target=tool(19173, reusable=True),
             teleport=dict(x=33011, y=32392, floor=-10))
    callback('copper-key-exit', 4661, 'actions_key2',
             [guard(53), dict(pending(55), maximum=1)],
             requires_world_admission=True, item_on_target=tool(19173, reusable=True),
             teleport=dict(x=33008, y=32392, floor=-10))
    callback('enter-dormitory', 4534, 'movements_dormitory_teleport', progress(55, 56),
             trigger='step_in', requires_world_admission=True, return_on_failure=True,
             teleport=dict(x=33015, y=32440, floor=-10),
             failure_teleport=dict(x=33018, y=32437, floor=-10))
    callback('crumpled-paper', 4669, 'actions_bookcase', [pending('bookcase')],
             requires_world_admission=True, effects=dict(item_reward=amount(19158)))
    callback('open-candle-cache', 4639, 'actions_key1', [guard(31, preserve=False)],
             appearance=8708, requires_world_admission=True,
             item_on_target=tool(19166), effects=dict(transform=8709))
    for action, before, after, reward in ((4644, 36, 'mission36a', 19101), (4645, 'mission36a', 37, 19102)):
        callback(f'blood-vial-{action}', action, 'actions_blood', progress(before, after),
                 requires_world_admission=True, item_on_target=tool(19100),
                 effects=dict(item_reward=amount(reward)))
    for script, actions, stages, item in (
        ('actions_pyramids1', range(4646, 4650),
         ((38, 'mission38a'), ('mission38a', 'mission38b'),
          ('mission38b', 'mission38c'), ('mission38c', 39)), 19133),
        ('actions_pyramids2', range(4663, 4668),
         tuple((before, after) for before, after in
               zip((38, 'mission38a', 'mission38b', 'mission38c', 'mission38c'), range(62, 67))), 18932),
    ):
        for action, (before, after) in zip(actions, stages):
            storage = progress(before, after)
            if item == 18932:
                storage.insert(0, guard(61))
            callback(f'pyramid-{action}', action, script, storage,
                     requires_world_admission=True, item_on_target=tool(item, reusable=True))
    for index in range(3):
        callback(f'inscription-{index + 1}', 4651 + index, 'actions_inscriptions',
                 progress(45 + index, 46 + index), requires_world_admission=True)
    shovel = tool(3457, reusable=True)
    shovel['alternatives'] = [amount(5710)['item']]
    for index, (x, y) in enumerate(((33064, 32435), (33061, 32428), (33065, 32423)), 1):
        # Retain the selected shovel and grant a single personal dig result.
        row = callback(f'dig-tear-{index}', None, 'actions_tears', progress(14, f'smalldragontears{index}'),
                       appearance=19099, requires_world_admission=True, item_on_target=shovel,
                       effects=dict(item_reward=amount(19084)),
                       sources=[source('data-global/scripts/lib/register_actions.lua', '392-410')])
        row['selector']['position'] = dict(x=x, y=y, floor=-10)
    for name, action, storage, lines in (
        ('dig-scroll-piece', 4654, progress(49, 50), '448-453'),
        ('dig-torn-scroll', 4668, [dict(guard('mission71', preserve=False), set=2)], '454-458'),
    ):
        callback(name, action, 'actions_scroll', storage, requires_world_admission=True,
                 item_on_target=shovel, effects=dict(item_reward=amount(18933)),
                 sources=[source('data-global/scripts/lib/register_actions.lua', lines)])
    row = callback('priestess-scroll', None, 'actions_caixa', progress(67, 68),
                   requires_world_admission=True, effects=dict(item_reward=amount(18933)))
    row['selector']['unique'] = 4663
    row = callback('cast-incantation', None, 'actions_sacrifice', progress(74, 75),
                   requires_world_admission=True, appearance=3530, item_on_target=tool(18934),
                   offerings=[dict(amount(19160), position=dict(x=33015, y=32418, floor=-11))],
                   success_message="The scroll burns to dust. The magic stutters. Omrabas' soul flees to his old hideaway.")
    row['selector']['position'] = dict(x=33015, y=32418, floor=-11)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--brain-heater', action='store_true',
                        help='Project only the heater into the split Drefia world document')
    args = parser.parse_args()
    if args.brain_heater:
        path = ROOT / f'content/quests/world-callbacks/{SLUG}.json'
        packet = json.loads(path.read_bytes())
        heater, = (row for row in world_content() if row['key'].endswith('-brain-heater'))
        index, = (i for i, row in enumerate(packet['callbacks']) if row['key'] == heater['key'])
        packet['callbacks'][index] = heater
        write(path, packet, args.check)
        return
    offers, callbacks = npc_content(ROOT)
    world = world_content()
    packet = json.loads((ROOT / WORLD).read_bytes())
    additions = {row['key']: row for row in world}
    packet['callbacks'] = sorted(
        [row for row in packet['callbacks'] if row['key'] not in additions] + world,
        key=lambda row: row['key'],
    )
    base = json.loads((ROOT / 'content/quests/missions/quest-state.json').read_bytes())
    existing = {t['key'] for q in base['quests'] if q['quest'] == QUEST for t in q['tracks']}
    added = {s['track'] for row in callbacks + world for s in row['storage']} - existing
    tracks = [dict(key=key, quest=QUEST, initial=-1, min=-1,
                   max=2 if key == track('mission71') else 1, writable=True,
                   sources=[source('data-global/lib/core/storages.lua', '2000-2081')])
              for key in sorted(added)]
    write(ROOT / WORLD, packet, args.check)
    write(ROOT / f'content/quests/npc-offers/{SLUG}.json', dict(schema=1, offers=offers), args.check)
    write(ROOT / f'content/quests/npc-callbacks/{SLUG}.json',
          dict(schema=1, tracks=tracks, callbacks=callbacks), args.check)
    objectives_path = ROOT / 'content/quests/authored-death-objectives.json'
    objectives = json.loads(objectives_path.read_bytes())
    key = 'oteryn:quest-death/gravedigger-necromancer-servant'
    servant = dict(
        key=key, quest=QUEST, creature='oteryn:creature.necromancer_servant',
        stage=track(56), stage_value=1, counter=track(57), required=1,
        minimum=dict(x=33008, y=32434, floor=-11),
        maximum=dict(x=33017, y=32440, floor=-11),
        guardian=dict(position=dict(x=33011, y=32437, floor=-11), respawn_ms=60000),
        sources=[source(scene('movements_necromancer_servant'), '1-18'),
                 source(scene('creaturescripts_necromancer_servant'), '1-12')],
    )
    objectives['objectives'] = [row for row in objectives['objectives'] if row['key'] != key] + [servant]
    write(objectives_path, objectives, args.check)
    for path, document in world_outputs(ROOT).items():
        write(ROOT / path, document, args.check)


if __name__ == '__main__':
    main()

"""Project the Fandom backpack while preserving Crystal's numeric source.

Crystal 201189f8 data-global/startup/tables/chest.lua:1089-1096 gives one
dagger numerically. Its comment and Fandom agree on two separate daggers.
"""
import copy

WIKI = 'https://tibia.fandom.com/index.php?curid=3796&oldid=683944'
PILOT = 'canary:reward-claim/kv/poisondaggers'
POSITION = {'x': 33155, 'y': 31880, 'z': 11}
SOURCE = [[3448, 30], [3299, 1]]
TARGET = [[3448, 30], [3299, 1], [3299, 1]]


def source_reward(unique, position, pairs):
    if unique != 6068:
        return pairs
    if position != POSITION or pairs != SOURCE:
        raise ValueError('POISON_DAGGERS_SOURCE_DRIFT')
    return copy.deepcopy(TARGET)


def correct_canonical(pilot, position, reward):
    if pilot != PILOT:
        return

    def ref(item):
        return {'family': 'Item', 'key': f'oteryn:item.tibia.i{item}',
                'revision': 'definition-r1'}

    expected = {'container': ref(2854),
                'items': [{'item': ref(item), 'count': count} for item, count in SOURCE]}
    if position != POSITION or reward != expected:
        raise ValueError('POISON_DAGGERS_CANONICAL_DRIFT')
    reward['items'].append(copy.deepcopy(reward['items'][1]))

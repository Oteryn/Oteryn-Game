"""Owned selected encounter entry bindings; the native death owner grants kill credit."""
import hashlib
import json

from quest_native_witness import source_shard_digest


def worlds(root):
    path = 'content/quests/definitions/quests-00200-00299.json'
    # Keep the canonical identity and source shard authoritative.
    for shard in sorted((root / 'content/quests/definitions').glob('quests-*.json')):
        raw = shard.read_bytes()
        for index, row in enumerate(json.loads(raw)['records']):
            definition = row['definition']
            if definition['identity']['key'] != 'oteryn:quest.hidden_threats_quest':
                continue
            recipe = definition.get('recipe') or definition['oteryn_recipe']['payload']['recipe']
            if [(s['kind'], s['count']) for s in recipe['stages']] != [('explore',1),('kill',5),('use',1),('complete',1)]:
                raise ValueError('QUESTPC7_HIDDEN_SELECTED_RECIPE_DRIFT')
            path = shard.relative_to(root).as_posix()
            entry = {'key':'oteryn:quest-callback/questpc7-hidden-entry',
                'quest':definition['identity']['key'], 'trigger':'step_in',
                'selector':{'position':{'x':33079,'y':32015,'floor':-13},'appearance':10113,'unique':None,'action':None},
                'lever':None,'reversible':False,'passages':[],'teleport':None,
                'storage':[{'track':'oteryn:quest-progress/questpc7/hidden/programme','minimum':-1,'maximum':-1,'set':1},
                           {'track':'oteryn:quest-progress/questpc7/hidden/kills','minimum':-1,'maximum':-1,'set':0}],
                'minimum_level':None,'experience':None,'monk_reward':None,'offerings':[],
                'item_on_target':None,'return_on_failure':False,'failure_message':None,
                'success_message':'You have surveyed the concealed Corym chamber. Defeat five Coryms before searching its valuables.',
                'sources':[f'canonical:{path}:1#/records/{index}/definition:sha256:{source_shard_digest(raw)}']}
            chest = dict(entry, key='oteryn:quest-callback/questpc7-hidden-valuables', trigger='use',
                selector={'position':{'x':33080,'y':32014,'floor':-13},'appearance':2469,'unique':None,'action':None},
                storage=[{'track':'oteryn:quest-progress/questpc7/hidden/programme','minimum':1,'maximum':1,'set':2},
                         {'track':'oteryn:quest-progress/questpc7/hidden/kills','minimum':5,'maximum':5,'set':5,'preserve':True}],
                activation={'track':'oteryn:quest-progress/questpc7/hidden/programme','minimum':1,'maximum':1},
                completes=True, item_reward={'item':'oteryn:item.tibia.i3040','count':2,'contents':[],
                    'backpack_outputs':[{'item':f'oteryn:item.tibia.i{i}','count':1} for i in (3030,3032,3033)]},
                success_message='You recover the valuables hidden in the Corym chamber.')
            return [entry, chest]
    raise ValueError('QUESTPC7_HIDDEN_DEFINITION_MISSING')


def objectives(root):
    entry = worlds(root)[0]
    source_map = 'content/world/placements/region-z13-x129-y125.b3'
    sources = entry['sources'] + [
        'canary:04b83b512:data-otservbr-global/scripts/quests/hidden_threats/movement-chests_check.lua:18-22:sha256:0e00845e4ce1d3cf40dba3139210f86bc96dcb0f8f3242345a4a01aa3badc9b4',
        source_map + ':sha256:' + hashlib.sha256((root / source_map).read_bytes()).hexdigest(),
    ]
    rows=[]
    for species in ['charlatan','skirmisher','vanguard']:
        rows.append({'key':'oteryn:quest-death/questpc7-hidden-'+species,
            'quest':entry['quest'],'creature':'oteryn:creature.corym_'+species,
            'stage':'oteryn:quest-progress/questpc7/hidden/programme','stage_value':1,
            'counter':'oteryn:quest-progress/questpc7/hidden/kills','required':5,
            'minimum':{'x':33077,'y':32014,'floor':-13},
            'maximum':{'x':33081,'y':32017,'floor':-13},
            'guardian':{'position':{'x':33080,'y':32015,'floor':-13},'respawn_ms':60000} if species=='charlatan' else None,
            'sources':sources})
    return rows


BERSERKER = 'oteryn:quest.berserker_treasure_quest'
BLACK_KNIGHT = 'oteryn:quest.black_knight_quest'
BLACK_KNIGHT_CHAMBER = 'oteryn:quest-progress/black-knight/chamber'
BLACK_KNIGHT_KILLS = 'oteryn:quest-progress/black-knight/kills'
BLACK_KNIGHT_SOURCE = 'https://tibia.fandom.com/index.php?curid=5609&oldid=855038'


def position(x, y, floor):
    return {'x': x, 'y': y, 'floor': floor}


def black_knight_entry(root):
    path = 'content/quests/definitions/quests-00000-00099.json'
    raw = (root / path).read_bytes()
    index = next(i for i, row in enumerate(json.loads(raw)['records'])
                 if row['definition']['identity']['key'] == BLACK_KNIGHT)
    canonical = f'canonical:{path}:1#/records/{index}/definition:sha256:{source_shard_digest(raw)}'
    return {
        'key': 'oteryn:quest-callback/black-knight-chamber',
        'quest': BLACK_KNIGHT,
        'trigger': 'step_in',
        'selector': {'position': position(32874, 31948, -11), 'appearance': 351,
                     'unique': None, 'action': None},
        'lever': None, 'reversible': False, 'passages': [], 'teleport': None,
        'storage': [
            {'track': BLACK_KNIGHT_CHAMBER, 'minimum': 0, 'maximum': 0, 'set': 1},
            {'track': BLACK_KNIGHT_KILLS, 'minimum': 0, 'maximum': 0, 'set': 0},
        ],
        'track_initials': {BLACK_KNIGHT_CHAMBER: 0, BLACK_KNIGHT_KILLS: 0},
        'minimum_level': 50, 'offerings': [], 'item_on_target': None,
        'return_on_failure': False, 'failure_message': None,
        'requires_world_admission': True,
        'sources': [canonical, BLACK_KNIGHT_SOURCE,
                    'content/world/placements/region-z11-x128-y124.b3:32874,31948,11'],
    }


def classic_objectives(root):
    berserker_spawns = []
    for path in sorted((root / 'content/world/spawns').glob('spawns-*.json')):
        for row in json.loads(path.read_bytes())['records']:
            for point in row['declaration']['points']:
                cell = point['cell']
                if (point['creature'] == 'oteryn:creature.orc_berserker' and cell['floor'] == 11
                        and 33170 <= cell['x'] <= 33200 and 31910 <= cell['y'] <= 31935):
                    berserker_spawns.append(path.relative_to(root).as_posix())
    if len(berserker_spawns) < 6:
        raise ValueError('Berserker Treasure downstairs spawn area changed')
    held_path = 'content/world/spawns/held-bosses.json'
    held = [row['point'] for row in json.loads((root / held_path).read_bytes())['records']
            if row['point']['creature'] == 'oteryn:creature.black_knight']
    if len(held) != 1 or held[0]['cell'] != {'x': 32874, 'y': 31946, 'floor': 11}:
        raise ValueError('Black Knight chamber spawn changed')
    return [
        {
            'key': 'oteryn:quest-death/berserker-treasure',
            'quest': BERSERKER, 'creature': 'oteryn:creature.orc_berserker',
            'stage': 'oteryn:quest-progress/chosen-source/berserker_treasure_quest/s1',
            'stage_value': 1, 'counter': 'oteryn:quest-progress/berserker-treasure/kills',
            'required': 6,
            'minimum': position(33170, 31910, -11), 'maximum': position(33200, 31935, -11),
            'sources': ['https://tibia.fandom.com/index.php?curid=14794&oldid=295250',
                        'content/quests/definitions/quests-00000-00099.json:chosen Berserker Treasure s2',
                        *sorted(set(berserker_spawns))],
        },
        {
            'key': 'oteryn:quest-death/black-knight',
            'quest': BLACK_KNIGHT, 'creature': 'oteryn:creature.black_knight',
            'stage': BLACK_KNIGHT_CHAMBER, 'stage_value': 1,
            'counter': BLACK_KNIGHT_KILLS, 'required': 1,
            'minimum': position(32868, 31944, -11), 'maximum': position(32880, 31955, -11),
            'guardian': {'position': position(32874, 31946, -11),
                         'respawn_ms': held[0]['respawn_ms']},
            'sources': [BLACK_KNIGHT_SOURCE, held_path],
        },
    ]


def corym_works_doors(root):
    """Crystal, Global silent on the native selector and storage allocation."""
    import sys

    sys.path.insert(0, str(root / 'tools/content-schema/world-authoring'))
    import world_region_codec as codec

    palette = json.loads((root / 'content/world/placements/index.json').read_bytes())['palette']
    actions = {45974, 45975, 45976}
    doors = {}
    for region_x in (128, 129):
        region = f'content/world/placements/region-z12-x{region_x:03d}-y125.b3'
        for _, tiles in codec.decode_region((root / region).read_bytes())[3]:
            for x, y, _, house, _, items in tiles:
                if house:
                    continue
                for ordinal, (index, _, attrs) in enumerate(item for item in items if not item[1]):
                    action = (attrs or {}).get('action')
                    if action in actions:
                        appearance = palette[index]['source_item_id']
                        if action in doors or appearance not in {1642, 1644}:
                            raise ValueError('Corym Works door selector changed')
                        doors[action] = (position(x, y, -12), ordinal, appearance, region)
    if doors.keys() != actions:
        raise ValueError('Missing Corym Works door')
    callbacks = []
    for action, (at, ordinal, appearance, region) in sorted(doors.items()):
        callbacks.append({
            'key': f'oteryn:quest-callback/hidden-threats/corym-works-door-{action}',
            'quest': 'oteryn:quest.hidden_threats_quest',
            'trigger': 'use',
            'selector': {'position': at, 'appearance': appearance, 'action': action,
                         'unique': None, 'native': {'position': at, 'appearance': appearance,
                                                    'ordinal': ordinal}},
            'lever': None, 'reversible': False, 'passages': [], 'teleport': None,
            'storage': [{'track': f'oteryn:quest-progress/storage/{action}',
                         'minimum': -1, 'maximum': -1, 'set': 1}],
            'activation': {'track': f'oteryn:quest-progress/storage/{action}',
                           'minimum': -1, 'maximum': -1},
            'offerings': [],
            'item_on_target': {'item': 'oteryn:item.tibia.i27269', 'count': 1,
                               'selected_instance': True, 'reusable': True},
            'requires_world_admission': True, 'return_on_failure': False,
            'failure_message': None, 'success_message': 'The forged key unlocks the door.',
            'sources': [
                'https://tibia.fandom.com/index.php?curid=83384&oldid=849215',
                'crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/hidden_threats/action-corym_works_doors.lua#L3-L19',
                region,
            ],
        })
    return callbacks

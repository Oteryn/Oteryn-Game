"""Chosen live entrance guards; source anchors are verified against the retained map."""

import json
from pathlib import Path


def _requirements(root, quest, shard, route_tools=()):
    path = Path(root) / 'content/quests/definitions' / shard
    definitions = [record['definition'] for record in json.loads(path.read_text())['records']
                   if record['definition']['identity']['key'] == 'oteryn:quest.' + quest]
    if len(definitions) != 1:
        raise ValueError('M03 needs one canonical quest definition: ' + quest)
    definition = definitions[0]
    recipe = definition.get('recipe') or definition.get('oteryn_recipe', {}).get('payload', {}).get('recipe')
    if not recipe:
        raise ValueError('M03 needs canonical recipe requirements: ' + quest)
    requirements = recipe['requirements']
    level, premium, prerequisites = (requirements['min_level'], requirements['premium'],
                                      requirements['prerequisites'])
    if (set(requirements) - {'basis', 'min_level', 'premium', 'prerequisites'}
            or type(level) is not int or not 0 <= level <= 2**32 - 1
            or type(premium) is not bool or not isinstance(prerequisites, list)
            or any(not isinstance(value, str) for value in prerequisites)):
        raise ValueError('invalid canonical admission requirements: ' + quest)
    prerequisites = set(prerequisites)
    unsupported = prerequisites - {'All regular blessings', 'Vocation promotion'} - set(route_tools)
    if unsupported:
        raise ValueError('unsupported prerequisite for ' + quest + ': ' + repr(sorted(unsupported)))
    admission = {}
    if 'All regular blessings' in prerequisites:
        admission['regular_blessings'] = True
    if 'Vocation promotion' in prerequisites:
        admission['promotion'] = True
    if premium:
        admission['premium'] = True
    return level or None, admission or None


def callbacks(root):
    source = 'crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/'
    anniversary_level, anniversary_admission = _requirements(
        root, '25_years_of_tibia_quest', 'quests-00200-00299.json')
    pits_level, pits_admission = _requirements(
        root, 'the_pits_of_inferno_quest', 'quests-00000-00099.json', ('Rope', 'Shovel'))
    entrances = []
    # Source registerArea covers all nine retained pieces of the Thais machine.
    for y in range(32164, 32167):
        for x in range(32429, 32432):
            appearance = 25091 + (y - 32164) * 3 + x - 32429
            name = 'anniversary' if appearance == 25096 else f'anniversary-{appearance}'
            entrances.append((
                name, '25_years_of_tibia_quest', 'use', (x, y, -8), 1, appearance,
                anniversary_level, dict(anniversary_admission) if anniversary_admission else None,
                (33453, 31030, -8), '25_years_of _tibia_quest/actions_time_machine.lua:1-49'))
    entrances.append((
        'pits', 'the_pits_of_inferno_quest', 'step_in', (32791, 32331, -10), 0, 354,
        pits_level, pits_admission, None,
        'the_pits_of_inferno_quest/movements_holy_tible_tile.lua:1-4'))
    rows = []
    for name, quest, trigger, at, ordinal, appearance, level, admission, destination, citation in entrances:
        position = dict(zip(('x', 'y', 'floor'), at))
        rows.append(dict(
            key='oteryn:quest-callback/qm03/' + name, quest='oteryn:quest.' + quest,
            trigger=trigger, selector=dict(position=position, unique=None, action=None,
                appearance=appearance, native=dict(position=position, ordinal=ordinal,
                                                    appearance=appearance)),
            admission=admission, minimum_level=level,
            effects=dict(scripted_teleport=True) if destination else [],
            lever=None, reversible=False, passages=[],
            teleport=dict(zip(('x', 'y', 'floor'), destination)) if destination else None,
            storage=[dict(track='oteryn:quest-progress/chosen-source/' + quest + '/s1',
                          minimum=-1, maximum=1, set=1, at_least=True)],
            requires_world_admission=True, offerings=[],
            return_on_failure=trigger == 'step_in',
            failure_message='You do not meet the entrance requirements.',
            sources=[source + citation,
                     'OTERYN_CHOSEN_ADMISSION:recipe.requirements;initial-entry-only',
                     'OTERYN_CHOSEN_ENTRANCE:retained-source-destination' if name == 'pits'
                     else 'OTERYN_SOURCE_USE:retained-time-machine-counterpart']))
    return rows


def machine_returns(root):
    """Bind retained source return pieces; no live entrance requirements on egress."""
    import sys
    sys.path.insert(0, str(Path(root) / 'tools/content-schema/world-authoring'))
    import world_region_codec
    import copy
    palette = json.loads((Path(root) / 'content/world/placements/index.json').read_text())['palette']
    tiles = {(tile[0], tile[1]): tile for _, sector in world_region_codec.decode_region(
        (Path(root) / 'content/world/placements/region-z08-x130-y121.b3').read_bytes())[3]
        for tile in sector}
    rows = []
    for entrance in callbacks(root):
        appearance = entrance['selector']['appearance']
        if not 25091 <= appearance <= 25099 or appearance == 25098:
            continue
        position = {'x':33452 + (appearance - 25091) % 3,
                    'y':31027 + (appearance - 25091) // 3, 'floor':-8}
        tile = tiles[position['x'], position['y']]
        matches = [ordinal for ordinal, (p, depth, attrs) in enumerate(tile[5])
                   if palette[p]['source_item_id'] == appearance and depth == 0 and attrs is None]
        if tile[3] or len(matches) != 1:
            raise ValueError('ambiguous retained machine return: ' + str(appearance))
        row = copy.deepcopy(entrance)
        row['key'] = 'oteryn:quest-callback/qm03/anniversary-return-' + str(appearance)
        row['selector'] = dict(position=position, unique=None, action=None, appearance=appearance,
                               native=dict(position=position, ordinal=matches[0], appearance=appearance))
        # A read-only return does not request a personal progress-write permit.
        row['requires_world_admission'] = False
        row['admission'] = None
        row['minimum_level'] = None
        row['teleport'] = dict(x=32430, y=32167, floor=-8)
        row['storage'][0].update(minimum=0, preserve=True)
        row['storage'][0].pop('at_least')
        row['failure_message'] = None
        row['sources'] = [source for source in row['sources'] if not source.startswith('OTERYN_CHOSEN_ADMISSION:')]
        row['sources'].append('OTERYN_SOURCE_RETURN:ungated;progress-preserving;retained-machine-counterpart')
        rows.append(row)
    return rows


def lion_statues(root, quest):
    """Bind Crystal's two flower-gated Uses to the retained statue placements."""
    import sys
    sys.path.insert(0, str(Path(root) / 'tools/content-schema/world-authoring'))
    import world_region_codec

    placements = Path(root) / 'content/world/placements'
    region = 'region-z08-x130-y121.b3'
    palette = json.loads((placements / 'index.json').read_text())['palette']
    tiles = {(tile[0], tile[1]): tile for _, sector in world_region_codec.decode_region(
        (placements / region).read_bytes())[3] for tile in sector}
    source = 'crystal:201189f871d23597b82caf88fd611454a2ddefb8:'
    appearance = 34015
    for x, other_x in ((33516, 33521), (33521, 33516)):
        y, floor = 31043, -8
        tile = tiles[x, y]
        objects = [(entry, attrs) for entry, depth, attrs in tile[5] if depth == 0]
        matches = [ordinal for ordinal, (entry, attrs) in enumerate(objects)
                   if palette[entry]['source_item_id'] == appearance and attrs is None]
        if tile[3] or len(matches) != 1 or (other_x, y + 1) not in tiles:
            raise ValueError(f'unbound Temporal Tides lion statue at {x},{y},{floor}')
        ordinal, = matches
        position = dict(x=x, y=y, floor=floor)
        destination = dict(x=other_x, y=y + 1, floor=floor)
        name = f'lion-statue-{x}'
        callback = dict(
            key='oteryn:quest-callback/m03/25-years/' + name, quest=quest,
            trigger='use', selector=dict(position=position, unique=None, action=None,
                appearance=appearance, native=dict(position=position, ordinal=ordinal,
                                                    appearance=appearance)),
            lever=None, reversible=False, passages=[], teleport=destination,
            storage=[dict(track='oteryn:quest-progress/chosen-source/25_years_of_tibia_quest/s1',
                          minimum=0, maximum=1, set=0, preserve=True)],
            offerings=[],
            present=[dict(item='oteryn:item.tibia.i34008', count=1)],
            return_on_failure=False, failure_message='Carry a white silk flower to pass.',
            effects=dict(scripted_teleport=True, teleport_effect=12),
            sources=[source + 'data-global/scripts/quests/25_years_of _tibia_quest/actions_lion_statue.lua:1-42',
                     source + 'src/utils/utils_definitions.hpp:67',
                     'https://www.tibiawiki.com.br/index.php?curid=53542&oldid=445621',
                     f'content/world/placements/{region}:{x},{y},8/ordinal{ordinal}'])
        yield dict(key=name, completes=False, trigger=dict(kind='map_use', callback=callback))


def machine_document(root):
    """Keep all counterparts under the same catalogue-scoped counter owner.

    The two authored central routes are inputs; the other retained parts are
    derived aliases. Re-running the generator replaces only those aliases.
    """
    path = Path(root) / 'content/quests/authored-bindings/m03-25-years-time-machine.json'
    document = json.loads(path.read_text())
    quest, = document['quests']
    central = [stage for stage in quest['stages'] if stage['key'] in ('s1','s1-return')]
    if [stage['key'] for stage in central] != ['s1','s1-return']:
        raise ValueError('missing authored central machine routes')
    quest['stages'] = central
    entrances = [row for row in callbacks(root)
                 if row['quest'] == quest['quest'] and row['selector']['appearance'] != 25098]
    for row in entrances + machine_returns(root):
        appearance = row['selector']['appearance']
        row['storage'][0]['minimum'] = 0
        returning = row['storage'][0].get('preserve',False)
        if not returning:
            row['track_initials'] = {row['storage'][0]['track']:0}
        quest['stages'].append(dict(key=('s1-return-part-' if returning else 's1-part-') + str(appearance),
                                   completes=False,trigger=dict(kind='map_use',callback=row)))
    import qmech_m03_entry_bindings
    guards = {row['selector']['appearance']: row
              for row in qmech_m03_entry_bindings.callbacks(root)
              if row['quest'] == quest['quest'] and row.get('character_requirements')}
    for stage in quest['stages']:
        callback = stage['trigger']['callback']
        if not callback.get('admission'):
            continue
        source = guards[callback['selector']['appearance']]
        if any(callback[field] != source[field]
               for field in ('quest', 'trigger', 'selector', 'teleport', 'minimum_level')):
            raise ValueError('M03 authored/source entrance owners disagree')
        callback.update(requires_world_admission=True,
                        character_requirements=source['character_requirements'],
                        storage=source['storage'], return_on_failure=source['return_on_failure'])
        callback['sources'] = sorted(set(callback['sources'] + source['sources']))
    quest['stages'].extend(lion_statues(root, quest['quest']))
    return document

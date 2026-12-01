#!/usr/bin/env python3
"""Rebuild batch-four callbacks and source-only NPC packets offline.

The committed packets are authored inputs, not an executable Lua interpreter.
Existing callback keys outside those inputs retain their values. The combined
registry is sorted by key, matching the batch-three compiler.
No dialogue manifest, NPC qualification, item, map or quest recipe is changed.
The default requires every registered packet. Explicit --quests and --available modes
support regenerating independently cherry-picked quest inputs.
"""
import argparse
import copy
import json
from pathlib import Path
import re
import sys
import unicodedata

SOURCE_REVISION = 'zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8'
SOURCE_PREFIX = 'crystal:201189f871d23597b82caf88fd611454a2ddefb8:'
INPUT_DIRECTORY = Path('tools/content-schema/quest-authoring/batches/quests4')
CALLBACK_OUTPUT = Path('content/quests/world-callbacks.json')
NPC_OUTPUT_DIRECTORY = Path('content/dialogues/quest-sources')
QUEST_ORDER = (
    'cults_of_tibia', 'dreamers_challenge_quest', 'elemental_spheres',
    'formogar_mine_hoist', 'kilmaresh', 'koshei_the_deathless_quest',
    'krailos', 'lions_rock', 'newhaven', 'rotten_blood_quest', 'spirit_hunters',
    'svargrond_arena', 'thais_lighthouse', 'the_explorer_society',
    'the_first_dragon', 'the_hunt_for_the_sea_serpent', 'the_lost_brother',
    'the_order_of_lion_quest', 'the_spike_tasks', 'tibia_tales',
    'triangle_tower_quest', 'unnatural_selection', 'waterfall',
)
QUEST_OWNERS = {
    'cults_of_tibia': 'oteryn:quest.cults_of_tibia_quest',
    'dreamers_challenge_quest': 'oteryn:quest.dreamer_s_challenge_quest',
    'elemental_spheres': 'oteryn:quest.elemental_spheres_quest',
    'formogar_mine_hoist': 'oteryn:quest.formogar_mine_hoist',
    'kilmaresh': 'oteryn:quest.kilmaresh_quest',
    'koshei_the_deathless_quest': 'oteryn:quest.koshei_the_deathless_quest',
    'krailos': 'oteryn:quest.krailos_quest',
    # Existing Questline/InnerSanctum.Message tracks are owned by Tibia Tales.
    'lions_rock': 'oteryn:quest.tibia_tales',
    'newhaven': 'oteryn:quest.newhaven_quest',
    'rotten_blood_quest': 'oteryn:quest/rotten-blood',
    'spirit_hunters': None,
    'svargrond_arena': 'oteryn:quest.barbarian_arena_quest',
    'thais_lighthouse': 'oteryn:quest.thais_lighthouse_quest',
    'the_explorer_society': 'oteryn:quest.the_explorer_society_quest',
    'the_first_dragon': 'oteryn:quest.the_first_dragon_quest',
    'the_hunt_for_the_sea_serpent': 'oteryn:quest.the_hunt_for_the_sea_serpent',
    'the_lost_brother': 'oteryn:quest.adventurers_guild',
    'the_order_of_lion_quest': 'oteryn:quest.the_order_of_the_lion_quest',
    'the_spike_tasks': 'oteryn:quest.spike_task',
    'tibia_tales': 'oteryn:quest.tibia_tales',
    'triangle_tower_quest': 'oteryn:quest.triangle_tower_quest',
    'unnatural_selection': 'oteryn:quest.unnatural_selection_quest',
    'waterfall': 'oteryn:quest.waterfall_quest',
}

PACKET_FIELDS = {
    'schema', 'quest_directory', 'source_repository_revision', 'callbacks',
    'runtime_exclusions', 'npc_source', 'step_inventory', 'preserved_claims',
}
CALLBACK_FIELDS = {
    'key', 'quest', 'trigger', 'selector', 'lever', 'reversible', 'passages',
    'teleport', 'storage', 'minimum_level', 'experience', 'monk_reward',
    'offerings', 'item_on_target', 'return_on_failure', 'failure_message',
    'success_message', 'native_rule', 'failure_teleport', 'remote_teleport',
    'sources', 'facing', 'effects', 'requires_world_admission', 'opening_only', 'world_requirements', 'track_initials', 'state_operations', 'character_requirements', 'achievements',
}
CALLBACK_REQUIRED = {
    'key', 'quest', 'trigger', 'selector', 'reversible', 'passages',
    'storage', 'offerings', 'return_on_failure', 'sources',
}
NATIVE_TRACKS = {
    'cults_symbol': (
        'oteryn:quest-progress/quest/u11_40/cults_of_tibia/barkless/mission',
        'oteryn:quest-progress/quest/u11_40/cults_of_tibia/barkless/temp',
        'oteryn:quest-progress/quest/u11_40/cults_of_tibia/barkless/objects',
    ),
    'unnatural_dance': (
        'oteryn:quest-progress/quest/u8_54/unnatural_selection/dance_status',
        'oteryn:quest-progress/quest/u8_54/unnatural_selection/mission03',
        'oteryn:quest-progress/quest/u8_54/unnatural_selection/questline',
    ),
}
# Pinned literal bindings, mirrored by world_callbacks/native.rs. These are
# selector/guard qualification data, not implementations of either state rule.
NATIVE_BINDINGS = {
    'cults_symbol': {
        'trigger': 'use', 'action': 5535,
        'positions': (
            (32731, 31531, -9), (32739, 31489, -9), (32739, 31507, -9),
            (32761, 31518, -9), (32720, 31545, -8), (32745, 31423, -8),
            (32742, 31410, -8), (32685, 31430, -8), (32746, 31462, -8),
            (32683, 31537, -9), (32740, 31494, -9), (32741, 31494, -9),
            (32745, 31523, -9),
        ),
        'ranges': ((0, 7), (0, 2147483647), (0, 2147483647)),
        'source': 'data-global/scripts/quests/cults_of_tibia/actions_cult_symbol.lua:',
    },
    'unnatural_dance': {
        'trigger': 'step_in', 'action': None,
        'positions': (
            (32990, 31496, -1), (32991, 31496, -1), (32992, 31496, -1),
            (32990, 31497, -1), (32991, 31497, -1), (32992, 31497, -1),
            (32990, 31498, -1), (32991, 31498, -1), (32992, 31498, -1),
        ),
        'ranges': ((1, 16), (-1, 3), (-1, 15)),
        'source': 'data-global/scripts/quests/unnatural_selection/movements_mission3_dance_dance_evolution.lua:',
    },
}
KEY = re.compile(r'oteryn:[A-Za-z0-9._:/-]+\Z')
SOURCE = re.compile(re.escape(SOURCE_PREFIX) + r'([^:\r\n]+):([1-9][0-9]*)(?:-([1-9][0-9]*))?\Z')
MAX_CALLBACKS = 511  # The runtime adds its existing dynamic Rotten Blood altar.
MAX_EFFECTS = 8


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, 'duplicate JSON field: ' + key)
        result[key] = value
    return result


def read(path):
    try:
        return json.loads(path.read_text(encoding='utf-8'), object_pairs_hook=unique_object)
    except (OSError, json.JSONDecodeError) as error:
        raise ValueError(f'{path}: {error}') from error


def encoded(value):
    # Keep mapping insertion order as well as callback order. The existing
    # world-callbacks document uses this exact JSON encoding.
    return json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + '\n'


def integer(value, minimum, maximum):
    return type(value) is int and minimum <= value <= maximum


def valid_key(value):
    return isinstance(value, str) and len(value) <= 128 and KEY.fullmatch(value) is not None


def fields(value, required, allowed, context):
    require(isinstance(value, dict), context + ': expected object')
    require(required <= value.keys() <= allowed, context + ': missing or unknown fields')


def position(value, context):
    fields(value, {'x', 'y', 'floor'}, {'x', 'y', 'floor'}, context)
    require(integer(value['x'], 0, 65535) and integer(value['y'], 0, 65535)
            and integer(value['floor'], -15, 0), context + ': invalid position')
    return value['x'], value['y'], value['floor']


def nullable_id(value, context):
    require(value is None or integer(value, 0, 65535), context + ': invalid u16')


def text_message(value, context):
    require(value is None or isinstance(value, str) and 0 < len(value.encode('utf-8')) <= 256
            and not any(character in value for character in ('\n', '\r', '\0')),
            context + ': invalid message')


def provenance(value, context, *, outfit=False):
    require(isinstance(value, list) and value, context + ': empty provenance')
    for reference in value:
        if outfit and isinstance(reference, str):
            pinned = re.fullmatch(r'crystal:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:(data-global/[a-zA-Z0-9_./-]+\.lua):sha256:[a-f0-9]{64}', reference)
            if pinned:
                require('..' not in pinned.group(1).split('/'), context + ': invalid source path')
                continue
        if (context == 'oteryn:quest-callback/lions-rock/ritual'
                and reference == 'https://www.tibiawiki.com.br/index.php?oldid=417414'):
            continue
        match = SOURCE.fullmatch(reference) if isinstance(reference, str) else None
        require(match is not None, context + ': callback source must use the exact Crystal pin and line')
        source_path, first, last = match.groups()
        require(not source_path.startswith(('/', '\\')) and '\\' not in source_path
                and '..' not in source_path.split('/') and source_path.endswith('.lua'),
                context + ': invalid source path')
        require(last is None or int(first) <= int(last), context + ': reversed source lines')


def validate_native(callback, context):
    rule = callback.get('native_rule')
    if rule is None:
        return
    require(isinstance(rule, dict), context + ': native_rule must be an object')
    kind = rule.get('kind')
    require(isinstance(kind, str) and kind in NATIVE_TRACKS, context + ': unknown native rule')
    parameter, low, high, owner = (
        ('symbol', 0, 12, QUEST_OWNERS['cults_of_tibia']) if kind == 'cults_symbol'
        else ('tile', 1, 9, QUEST_OWNERS['unnatural_selection'])
    )
    fields(rule, {'kind', parameter}, {'kind', parameter}, context + ': native_rule')
    require(integer(rule[parameter], low, high) and callback['quest'] == owner,
            context + ': invalid native identifier or owner')
    storage = callback['storage']
    require(len(storage) == 3 and {entry['track'] for entry in storage} == set(NATIVE_TRACKS[kind])
            and all(entry.get('preserve') is True for entry in storage),
            context + ': native rule requires exactly three preserved tracks')
    binding = NATIVE_BINDINGS[kind]
    expected = binding['positions'][rule[parameter] - low]
    selector = callback['selector']
    require(callback['trigger'] == binding['trigger']
            and selector.get('position') == dict(zip(('x', 'y', 'floor'), expected))
            and selector.get('action') == binding['action']
            and selector.get('unique') is None and selector.get('appearance') is None,
            context + ': native selector differs from pinned source')
    by_track = {entry['track']: entry for entry in storage}
    require(all((by_track[track]['minimum'], by_track[track]['maximum']) == bounds
                for track, bounds in zip(NATIVE_TRACKS[kind], binding['ranges'])),
            context + ': native guard differs from pinned source')
    require(any(source.startswith(SOURCE_PREFIX + binding['source']) for source in callback['sources']),
            context + ': native rule source file differs')
    require(all(callback.get(field) is None for field in (
        'lever', 'teleport', 'minimum_level', 'experience', 'monk_reward',
        'item_on_target', 'failure_message', 'success_message', 'facing',
    )) and not callback['reversible'] and not callback['return_on_failure']
        and not callback['passages'] and not callback['offerings'] and not callback.get('effects'),
        context + ': native rule has unrelated effects or feedback')


def within_room(cell, lower, upper):
    return cell[2] == lower[2] == upper[2] and all(
        lo <= value <= hi for value, lo, hi in zip(cell[:2], lower[:2], upper[:2])
    )


def validate_world_requirements(callback, context):
    requirements = callback.get('world_requirements', [])
    require(isinstance(requirements, list) and len(requirements) <= MAX_EFFECTS,
            context + ': invalid world requirements')
    for entry in requirements:
        fields(entry, {'position'}, {'position', 'appearance', 'ground_stack', 'ground'},
               context + ': world requirement')
        position(entry['position'], context + ': world requirement')
        appearance = entry.get('appearance', 0)
        stack = entry.get('ground_stack')
        ground = entry.get('ground')
        require(integer(appearance, 0, 65535)
                and (appearance != 0 or stack is not None or ground is not None),
                context + ': missing world requirement witness')
        if ground is not None:
            require(appearance == 0 and stack is None, context + ': competing ground witnesses')
            fields(ground, {'stacks'}, {'stacks'}, context + ': exact ground stacks')
            stack = ground['stacks']
        if ground is not None or stack is not None:
            count = 'quantity' if ground is not None else 'count'
            names = {'item', count} | ({'revision'} if ground is not None else set())
            require(isinstance(stack, list) and 1 <= len(stack) <= MAX_EFFECTS,
                    context + ': invalid ground stack bounds')
            for item in stack:
                fields(item, names, names, context + ': ground stack item')
                require(valid_key(item['item']) and item['item'].startswith('oteryn:item.')
                        and integer(item[count], 1, 100), context + ': invalid ground stack item')
                if ground is not None:
                    require(isinstance(item['revision'], str)
                            and re.fullmatch(r'[A-Za-z0-9._-]{1,128}', item['revision']),
                            context + ': invalid ground item revision')
    if requirements:
        require(not (callback['storage'] or callback.get('state_operations') or callback['offerings']
                     or callback.get('item_on_target')) or callback.get('requires_world_admission'),
                context + ': world requirement needs world admission')


def validate_scene(callback, scene, context):
    fields(scene, {'open', 'close'}, {
        'open', 'close', 'evacuate_open', 'evacuate_close', 'relocations',
        'remove_self', 'relocate_items_close',
    }, context)
    remove_self = scene.get('remove_self', False)
    move_items = scene.get('relocate_items_close', False)
    require(type(remove_self) is bool and type(move_items) is bool, context + ': invalid flags')
    require(not callback['offerings'] and not any(callback.get(name) is not None for name in (
                'item_on_target', 'experience', 'monk_reward', 'native_rule', 'outfit_reward'))
            and not any(callback['effects'].get(name) is not None for name in (
                'magic', 'transform', 'facing', 'outfit_reward')), context + ': incompatible scene')
    require((scene['open'] or remove_self)
            and (not remove_self or not callback['reversible'] and not scene['close'])
            and (not callback['reversible'] or scene['close']), context + ': invalid reversal')
    edited = set()
    for phase in ('open', 'close'):
        edits = scene[phase]
        require(isinstance(edits, list) and len(edits) <= 32, context + ': invalid edits')
        identities, tiles = set(), set()
        for edit in edits:
            fields(edit, {'position'}, {'position', 'remove', 'create', 'passable', 'allow_missing'}, context)
            tile = position(edit['position'], context)
            remove, create = edit.get('remove'), edit.get('create')
            passable, optional = edit.get('passable'), edit.get('allow_missing', False)
            require(all(value is None or integer(value, 1, 65535) for value in (remove, create))
                    and remove != create and (passable is None if create is None else type(passable) is bool)
                    and type(optional) is bool and (not optional or remove is not None)
                    and edit['position'] != callback['selector'].get('position')
                    and (tile, remove) not in identities, context + ': invalid edit')
            identities.add((tile, remove))
            tiles.add(tile)
        edited.update(tiles)
        moves = scene.get('evacuate_' + phase, [])
        require(isinstance(moves, list) and len(moves) <= MAX_EFFECTS, context + ': invalid evacuations')
        origins = set()
        for move in moves:
            names = {'from', 'players_to', 'creatures_to', 'all'}
            fields(move, names, names, context)
            origin = position(move['from'], context)
            require(type(move['all']) is bool and origin in tiles and origin not in origins,
                    context + ': invalid evacuation')
            origins.add(origin)
            for key in ('players_to', 'creatures_to'):
                landing = position(move[key], context)
                require(landing[2] == origin[2] and landing not in tiles, context + ': invalid landing')
        if phase == 'close' and move_items:
            require(moves and all(move['all'] for move in moves), context + ': invalid item relocation')
    relocations = scene.get('relocations', [])
    require(isinstance(relocations, list) and len(relocations) <= 32
            and not (relocations and (scene.get('evacuate_open') or scene.get('evacuate_close'))),
            context + ': invalid relocations')
    origins = set()
    for relocation in relocations:
        fields(relocation, {'from', 'to'}, {'from', 'to'}, context)
        landing = position(relocation['to'], context)
        sources = relocation['from']
        require(landing not in edited and isinstance(sources, list) and 1 <= len(sources) <= 32 - len(origins),
                context + ': invalid relocation')
        for source in sources:
            origin = position(source, context)
            require(origin in edited and origin not in origins and origin[2] == landing[2],
                    context + ': invalid relocation source')
            origins.add(origin)


def validate_effects(callback, context):
    """The optional Channel effects share the Rust world_callbacks closed shape."""
    legacy_facing = callback.get('facing')
    require(legacy_facing is None or integer(legacy_facing, 0, 3)
            and callback.get('teleport') is not None, context + ': invalid facing')
    effects = callback.get('effects', {})
    if isinstance(effects, list):
        require(len(effects) <= MAX_EFFECTS, context + ': invalid effects')
        for effect in effects:
            fields(effect, {'position','effect'}, {'position','effect'}, context + ': effect')
            position(effect['position'], context + ': effect')
            require(integer(effect['effect'],1,65535), context + ': invalid effect')
        require(callback.get('native_rule') is None or not effects, context + ': native rule has unrelated effects')
        effects = {}
    allowed = {'transform', 'facing', 'magic', 'portals', 'item_cycle', 'encounter', 'outfit_reward', 'reward_door', 'party_transfer', 'quest_completion', 'scripted_teleport', 'paired_transform', 'shared_latch', 'scene', 'base_vocation', 'teleport_effect', 'failure_teleport_effect', 'player_speech', 'return_home', 'source_appearance', 'item_reward', 'mount_filtered_rewards', 'timed_obstruction'}
    fields(effects, set(), allowed, context + ': effects')
    if 'teleport_effect' in effects:
        require(integer(effects['teleport_effect'], 1, 255)
                and (callback.get('teleport') is not None or effects.get('return_home') is True),
                context + ': invalid teleport_effect')
    if 'failure_teleport_effect' in effects:
        require(integer(effects['failure_teleport_effect'], 1, 255)
                and callback.get('teleport') is not None
                and callback['trigger'] == 'step_in' and callback['return_on_failure'],
                context + ': failure effect requires a returning STEP')
    if 'return_home' in effects:
        require(effects['return_home'] is True
                and callback['trigger'] == 'step_in'
                and callback['selector'].get('native') is not None
                and callback.get('teleport') is None and not callback['storage'],
                context + ': invalid home return')
    if 'paired_transform' in effects:
        pair = effects['paired_transform']
        fields(pair, {'position', 'appearances'}, {'position', 'appearances'}, context + ': paired transform')
        position(pair['position'], context + ': paired transform')
        appearances = pair['appearances']
        require(isinstance(appearances, list) and len(appearances) == 2
                and all(integer(value, 1, 65535) for value in appearances)
                and appearances[0] != appearances[1]
                and callback['trigger'] == 'use' and callback.get('lever') is not None
                and callback['selector'].get('position') is not None
                and callback['selector']['position'] != pair['position']
                and not callback['passages'] and callback.get('item_on_target') is None,
                context + ': invalid paired transform')
    if 'base_vocation' in effects:
        require(effects['base_vocation'] in ('sorcerer', 'druid', 'paladin', 'knight', 'monk'),
                context + ': invalid base vocation')
    if 'shared_latch' in effects:
        latch = effects['shared_latch']
        layout = {'switches', 'stations', 'room_min', 'room_max', 'exit', 'monster',
                  'warning_after_ms', 'reset_after_ms'}
        fields(latch, layout, layout, context + ': shared latch')
        groups = {}
        for group in ('switches', 'stations'):
            require(isinstance(latch[group], list) and 2 <= len(latch[group]) <= 8,
                    context + ': invalid latch group')
            groups[group] = {position(cell, context + ': latch cell') for cell in latch[group]}
            require(len(groups[group]) == len(latch[group]), context + ': duplicate latch cell')
        lower, upper, exit_cell = (
            position(latch[cell], context + ': latch cell') for cell in ('room_min', 'room_max', 'exit')
        )
        require(integer(latch['warning_after_ms'], 1, 3_599_999)
                and integer(latch['reset_after_ms'], latch['warning_after_ms'] + 1, 3_600_000),
                context + ': latch deadlines')
        fields(latch['monster'], {'position', 'creature'}, {'position', 'creature'}, context + ': latch monster')
        monster = position(latch['monster']['position'], context + ': latch spawn')
        require(valid_key(latch['monster']['creature']) and within_room(monster, lower, upper)
                and len(groups['switches']) == len(groups['stations'])
                and all(within_room(cell, lower, upper) for cell in groups['switches'] | groups['stations'])
                and not within_room(exit_cell, lower, upper)
                and callback['selector'].get('position') in latch['switches']
                and callback.get('lever') is not None and callback['reversible']
                and not callback['storage'] and not callback.get('state_operations')
                and effects.get('encounter') is None and effects.get('party_transfer') is None,
                context + ': invalid latch layout')
        scene = effects.get('scene')
        require(isinstance(scene, dict) and isinstance(scene.get('open'), list)
                and isinstance(scene.get('close'), list)
                and 0 < len(scene['open']) == len(scene['close'])
                and not any(scene.get(field) for field in ('relocations', 'evacuate_open', 'evacuate_close')),
                context + ': invalid barrier scene')
        for add, remove in zip(scene['open'], scene['close']):
            require(isinstance(add, dict) and isinstance(remove, dict)
                    and within_room(position(add.get('position'), context + ': barrier'), lower, upper)
                    and add.get('remove') is None and add.get('passable') is False
                    and remove.get('position') == add['position']
                    and remove.get('remove') == add.get('create') and remove.get('create') is None,
                    context + ': invalid barrier inverse')
    if 'scripted_teleport' in effects:
        require(type(effects['scripted_teleport']) is bool, context + ': invalid scripted teleport')
        if effects['scripted_teleport']:
            require(isinstance(callback.get('teleport'), dict)
                    and isinstance(callback.get('selector', {}).get('native'), dict)
                    and callback.get('actor_kind', 'player') == 'player',
                    context + ': scripted teleport requires native player destination')
    speech = effects.get('player_speech')
    if speech is not None:
        require(callback.get('actor_kind', 'player') == 'player'
                and isinstance(speech, str) and 1 <= len(speech) <= 255
                and speech.strip() == speech
                and all(unicodedata.category(char) != 'Cc' for char in speech),
                context + ': invalid player speech')
    obstruction = effects.get('timed_obstruction')
    if obstruction is not None:
        names = {'position', 'appearance', 'lifetime_ms'}
        fields(obstruction, names, names, context + ': timed obstruction')
        at = position(obstruction['position'], context + ': timed obstruction')
        native = callback.get('selector', {}).get('native')
        destination = callback.get('teleport')
        require(isinstance(native, dict) and isinstance(destination, dict)
                and at != position(native['position'], context + ': source')
                and at != position(destination, context + ': destination')
                and integer(obstruction['appearance'], 1, 65535)
                and integer(obstruction['lifetime_ms'], 1, 60000)
                and callback.get('trigger') == 'step_in'
                and callback.get('actor_kind', 'player') == 'player'
                and callback.get('return_on_failure') is True
                and not any(callback.get(field) for field in (
                    'storage', 'state_ops', 'state_operations', 'remote_teleport',
                    'reversible', 'lever', 'passages', 'world_requirements'))
                and all(value is None or field in ('timed_obstruction', 'teleport_effect')
                        or (field == 'scripted_teleport' and value is False)
                        for field, value in effects.items()),
                context + ': incompatible timed obstruction')
    require(not (callback.get('outfit_reward') is not None and effects.get('outfit_reward') is not None),
            context + ': duplicate outfit participant')
    outfit = callback.get('outfit_reward', effects.get('outfit_reward'))
    require(callback.get('native_rule') is None or outfit is None,
            context + ': native rule has unrelated outfit reward')
    require(legacy_facing is None or effects.get('facing') is None, context + ': conflicting destination facings')
    completion = effects.get('quest_completion')
    if completion is not None:
        fields(completion, set(), {'claimed_rewards'}, context + ': completion')
        claims = completion.get('claimed_rewards', [])
        require(isinstance(claims, list) and len(claims) <= 8
                and all(isinstance(key, str) and valid_key(key)
                        and key.startswith('oteryn:reward-claim.') for key in claims)
                and len(set(claims)) == len(claims), context + ': completion claims')
        require(callback['storage'] and any(
                    not storage.get('preserve', False)
                    and not storage['minimum'] <= storage['set'] <= storage['maximum']
                    for storage in callback['storage'])
                and not callback['reversible'] and callback.get('native_rule') is None
                and callback.get('monk_reward') is None
                and all(effects.get(field) is None for field in (
                    'portals', 'item_cycle', 'encounter', 'reward_door',
                    'party_transfer', 'outfit_reward', 'scene')) and outfit is None, context + ': incompatible completion')

    if outfit is not None:
        fields(outfit, {'outfit','addons'}, {'outfit','addons'}, context + ': outfit reward')
        require(isinstance(outfit['outfit'],str) and len(outfit['outfit'])<=160
                and re.fullmatch(r'oteryn:outfit\.[a-z0-9_]+',outfit['outfit']) is not None
                and integer(outfit['addons'],0,3), context + ': invalid outfit reward')
        require(callback['trigger']=='use' and callback['storage']
                and not any(s.get('read_only', False) for s in callback['storage'])
                and any(not s.get('preserve',False) and not s['minimum']<=s['set']<=s['maximum']
                        for s in callback['storage']), context + ': repeatable outfit reward')
    if 'source_appearance' in effects:
        selector = callback['selector']
        require(integer(effects['source_appearance'], 1, 65535)
                and callback['trigger'] == 'use' and callback.get('requires_world_admission')
                and selector.get('native') is not None
                and all(selector.get(field) is None for field in ('position', 'unique', 'action'))
                and all(callback.get(field) is None for field in ('lever', 'teleport', 'remote_teleport'))
                and not callback['passages']
                and integer(effects.get('transform'), 1, 65535)
                and effects['transform'] != effects['source_appearance']
                and all(effects.get(field) is None for field in ('encounter', 'scene', 'portals', 'item_cycle')),
                context + ': live appearance requires a fenced native Use and distinct transform')
    item_reward = effects.get('item_reward')
    if item_reward is not None:
        fields(item_reward, {'item', 'count', 'contents'}, {'item', 'count', 'contents'},
               context + ': item reward')
        require(valid_key(item_reward['item']) and item_reward['item'].startswith('oteryn:item.')
                and integer(item_reward['count'], 1, 1) and item_reward['contents'] == [],
                context + ': expected a single fixed item')
    pool = effects.get('mount_filtered_rewards')
    if pool is not None:
        fields(pool, {'mount', 'alternatives'}, {'mount', 'alternatives'}, context + ': reward pool')
        require(valid_key(pool['mount']) and pool['mount'].startswith('oteryn:content.mount.')
                and item_reward is not None and effects.get('source_appearance') is not None
                and not callback['reversible']
                and any(operation['effect'] == {'kind': 'set_now'}
                        for operation in callback.get('state_operations', []))
                and isinstance(pool['alternatives'], list) and 1 <= len(pool['alternatives']) <= 8,
                context + ': invalid mount-filtered pool')
        items = {item_reward['item']}
        for entry in pool['alternatives']:
            fields(entry, {'item'}, {'item', 'exclude_if_owned'}, context + ': reward alternative')
            require(valid_key(entry['item']) and entry['item'].startswith('oteryn:item.')
                    and entry['item'] not in items
                    and type(entry.get('exclude_if_owned', False)) is bool,
                    context + ': invalid or duplicated alternative')
            items.add(entry['item'])
        require(any(entry.get('exclude_if_owned') for entry in pool['alternatives']),
                context + ': no mount-dependent alternative')
    transform = effects.get('transform')
    require(transform is None or integer(transform, 1, 65535), context + ': invalid transform')
    facing = effects.get('facing')
    require(facing is None or facing in ('north', 'east', 'south', 'west')
            and callback.get('teleport') is not None, context + ': invalid destination facing')
    require(callback['trigger'] != 'step_out' or not callback['return_on_failure'],
            context + ': stepout cannot return to the departed tile')
    require(callback.get('native_rule') is None or all(value is None or (field == 'scripted_teleport' and value is False) for field, value in effects.items()),
            context + ': native rule has unrelated effects')
    magic = effects.get('magic')
    if magic is not None:
        fields(magic, {'position', 'effect'}, {'position', 'effect'}, context + ': magic')
        position(magic['position'], context + ': magic')
        require(integer(magic['effect'], 1, 65535), context + ': invalid magic effect')
    timed_encounter = (effects.get('encounter') or {}).get('timing') is not None
    personal_trial = (timed_encounter and callback['trigger'] == 'step_in'
                      and callback.get('requires_world_admission') and callback['storage']
                      and not callback['reversible'] and callback.get('lever') is None
                      and not callback['passages'] and not callback['offerings']
                      and callback.get('teleport') is None)
    operations = sum(effects.get(field) is not None for field in ('portals', 'item_cycle', 'encounter', 'reward_door', 'party_transfer'))
    require(operations <= 1 and (operations == 0 or callback['trigger'] == 'use'
            and (callback.get('lever') is not None or (effects.get('encounter') or {}).get('phase') == 'opposed_forces') and (not callback['storage'] or effects.get('party_transfer') is not None)
            and not callback['passages'] and callback.get('teleport') is None or personal_trial),
            context + ': incompatible map effects')
    if effects.get('scene') is not None:
        validate_scene(callback, effects['scene'], context + ': scene')
    party = effects.get('party_transfer')
    if party is not None:
        fields(party, {'activation_appearance', 'stations'}, {'activation_appearance', 'stations', 'carried_admission'}, context + ': party transfer')
        carried = party.get('carried_admission')
        if carried is not None:
            names = {'initiator', 'items', 'track', 'minimum', 'maximum', 'room_min', 'room_max'}
            fields(carried, names, names, context + ': carried admission')
            for cell in ('initiator', 'room_min', 'room_max'):
                position(carried[cell], context + ': carried admission')
            require(not callback['offerings'] and callback.get('opening_only') is True
                    and callback.get('requires_world_admission') is True
                    and isinstance(carried['items'], list) and isinstance(party['stations'], list)
                    and len(carried['items']) == len(party['stations'])
                    and all(valid_key(item) for item in carried['items'])
                    and valid_key(carried['track'])
                    and integer(carried['minimum'], -(2 ** 63), 2 ** 63 - 1)
                    and integer(carried['maximum'], carried['minimum'], 2 ** 63 - 1)
                    and any(not guard.get('preserve') and guard['track'] == carried['track']
                            and (guard['minimum'], guard['maximum']) == (carried['minimum'], carried['maximum'])
                            for guard in callback['storage']),
                    context + ': invalid carried admission')
        require(integer(party['activation_appearance'], 1, 65535)
                and party['activation_appearance'] in callback['lever']
                and callback.get('reversible') is True and callback['storage']
                and callback.get('minimum_level') is None and callback.get('experience') is None
                and callback.get('monk_reward') is None and callback.get('native_rule') is None
                and callback.get('item_on_target') is None
                and all(effects.get(field) is None for field in ('outfit_reward', 'transform', 'facing', 'magic')),
                context + ': incompatible party transfer')
        require(isinstance(party['stations'], list) and 1 <= len(party['stations']) <= MAX_EFFECTS
                and (carried is not None or len(callback['offerings']) == len(party['stations'])), context + ': party bounds')
        origins, destinations, altars = set(), set(), set()
        if carried is not None:
            lower, upper = (position(carried[field], context + ': party room')
                            for field in ('room_min', 'room_max'))
            initiator = position(carried['initiator'], context + ': party initiator')
        for station in party['stations']:
            names = {'from', 'to', 'vocation', 'offering'}
            fields(station, names, names, context + ': party station')
            origin = position(station['from'], context + ': party origin')
            destination = position(station['to'], context + ': party destination')
            altar = position(station['offering'], context + ': party altar')
            require(origin not in origins and destination not in destinations and altar not in altars
                    and origin != destination and station['vocation'] in ('sorcerer','druid','paladin','knight','monk')
                    and (carried is not None or sum(o['position'] == station['offering'] and o['count'] == 1 for o in callback['offerings']) == 1),
                    context + ': invalid or duplicated party station')
            origins.add(origin)
            destinations.add(destination)
            altars.add(altar)
        if carried is not None:
            require(initiator in origins and all(within_room(cell, lower, upper) for cell in destinations),
                    context + ': invalid carried party room')
    reward_door = effects.get('reward_door')
    if reward_door is not None:
        fields(reward_door, {'claim'}, {'claim'}, context + ': reward door')
        require(valid_key(reward_door['claim']) and reward_door['claim'].startswith('oteryn:reward-claim.')
                and callback.get('reversible') is True and callback['selector'].get('action') is not None
                and callback.get('item_on_target') is None and not callback['offerings']
                and effects.get('outfit_reward') is None and effects.get('transform') is None
                and effects.get('facing') is None and effects.get('magic') is None,
                context + ': incompatible reward door')
    pair = effects.get('portals')
    if pair is not None:
        fields(pair, {'appearance', 'portals'}, {'appearance', 'portals', 'lifetime_us'}, context + ': pair')
        require(integer(pair['appearance'], 1, 65535)
                and (pair.get('lifetime_us') is None or integer(pair['lifetime_us'], 1, 2**64-1)),
                context + ': invalid portal appearance/lifetime')
        require(isinstance(pair['portals'], list) and len(pair['portals']) == 2, context + ': paired endpoints required')
        positions = []
        for portal in pair['portals']:
            fields(portal, {'position', 'destination'}, {'position', 'destination'}, context + ': portal')
            positions.append(position(portal['position'], context + ': portal'))
            position(portal['destination'], context + ': destination')
        require(positions[0] != positions[1], context + ': duplicate portal endpoint')
    cycle = effects.get('item_cycle')
    if cycle is not None:
        fields(cycle, {'position', 'remove', 'create'}, {'position', 'remove', 'create'}, context + ': cycle')
        position(cycle['position'], context + ': cycle')
        require(integer(cycle['remove'], 1, 65535) and integer(cycle['create'], 1, 65535)
                and cycle['remove'] != cycle['create'], context + ': invalid item cycle')
    encounter = effects.get('encounter')
    if encounter is not None:
        names = {'minimum_level', 'players', 'monsters', 'room_min', 'room_max'}
        fields(encounter, names, names | {'phase', 'skirmish', 'timing'}, context + ': encounter')
        opposed = encounter.get('phase') == 'opposed_forces'
        require((opposed and isinstance(encounter.get('skirmish'), dict))
                or ('phase' not in encounter and 'skirmish' not in encounter),
                context + ': invalid encounter phase')
        if timed_encounter:
            timing = encounter['timing']
            names = {'spawn_after_ms', 'reset_after_ms'}
            fields(timing, names, names, context + ': timing')
            require(personal_trial and integer(timing['spawn_after_ms'], 1, 60000)
                    and integer(timing['reset_after_ms'], timing['spawn_after_ms'] + 1, 3600000),
                    context + ': invalid timed encounter')
        require(integer(encounter['minimum_level'], int(not opposed), 2**32-1) and not callback['reversible'],
                context + ': invalid encounter level/reversal')
        lower = position(encounter['room_min'], context + ': room min')
        upper = position(encounter['room_max'], context + ': room max')
        require(lower[2] == upper[2] and lower[0] <= upper[0] and lower[1] <= upper[1],
                context + ': invalid encounter room')

        def in_room(at):
            return at[2] == lower[2] and lower[0] <= at[0] <= upper[0] and lower[1] <= at[1] <= upper[1]

        for name in ('players', 'monsters'):
            require(isinstance(encounter[name], list) and (0 if timed_encounter and name == 'players' else 1) <= len(encounter[name])
                    <= (0 if timed_encounter and name == 'players' else MAX_EFFECTS),
                    context + ': invalid encounter ' + name)
        origins, destinations, monsters = set(), set(), set()
        for player in encounter['players']:
            fields(player, {'from', 'to'}, {'from', 'to'}, context + ': member')
            origin = position(player['from'], context + ': staging tile')
            destination = position(player['to'], context + ': landing tile')
            require(origin not in origins and (opposed or destination not in destinations)
                    and not in_room(origin) and in_room(destination), context + ': invalid encounter member')
            origins.add(origin)
            destinations.add(destination)
        for monster in encounter['monsters']:
            fields(monster, {'position', 'creature'}, {'position', 'creature'}, context + ': monster')
            at = position(monster['position'], context + ': spawn tile')
            require(at not in monsters and at not in destinations and in_room(at)
                    and valid_key(monster['creature']), context + ': invalid encounter spawn')
            monsters.add(at)
        if opposed:
            skirmish = encounter['skirmish']
            names = {'defenders', 'strike_period_ms', 'strike_max_damage', 'deadline_ms', 'exit', 'boss', 'escort'}
            fields(skirmish, names, names, context + ': skirmish')
            require(integer(skirmish['defenders'], 1, len(monsters) - 1)
                    and integer(skirmish['strike_period_ms'], 500, 10000)
                    and integer(skirmish['deadline_ms'], skirmish['strike_period_ms'], 3600000)
                    and isinstance(skirmish['strike_max_damage'], list) and len(skirmish['strike_max_damage']) == 2
                    and all(integer(damage, 1, 65535) for damage in skirmish['strike_max_damage'])
                    and not in_room(position(skirmish['exit'], context + ': exit')),
                    context + ': invalid skirmish limits')
            final_positions = set()
            for name in ('boss', 'escort'):
                monster = skirmish[name]
                fields(monster, {'position', 'creature'}, {'position', 'creature'}, context + ': ' + name)
                at = position(monster['position'], context + ': ' + name)
                require(in_room(at) and at not in final_positions and valid_key(monster['creature']),
                        context + ': invalid skirmish spawn')
                final_positions.add(at)


def validate_callback(callback, directory):
    context = directory + ' callback'
    fields(callback, CALLBACK_REQUIRED, CALLBACK_FIELDS, context)
    key = callback['key']
    require(valid_key(key) and key.startswith('oteryn:quest-callback/'), context + ': foreign or invalid key')
    require(QUEST_OWNERS[directory] is not None and callback['quest'] == QUEST_OWNERS[directory],
            key + ': foreign quest owner or owner not qualified')
    require(callback['trigger'] in ('use', 'step_in', 'step_out'), key + ': invalid trigger')
    selector = callback['selector']
    selector_fields = {'position', 'unique', 'action', 'appearance', 'native'}
    fields(selector, set(), selector_fields, key + ': selector')
    require(any(selector.get(field) is not None for field in ('position', 'unique', 'action', 'native')),
            key + ': selector requires position, unique, action or native binding')
    if selector.get('position') is not None:
        position(selector['position'], key + ': selector')
    for field in ('unique', 'action', 'appearance'):
        nullable_id(selector.get(field), key + ': selector ' + field)
    require(type(callback.get('requires_world_admission', False)) is bool,
            key + ': invalid world admission')
    if 'character_requirements' in callback:
        requirements = callback['character_requirements']
        fields(requirements, {'equipped_head_any_of'}, {'equipped_head_any_of'},
               key + ': character requirements')
        items = requirements['equipped_head_any_of']
        require(isinstance(items, list) and 1 <= len(items) <= 8
                and all(integer(item, 1, 65535) for item in items)
                and len(set(items)) == len(items)
                and callback['trigger'] == 'step_in' and callback['return_on_failure']
                and callback.get('teleport') is not None
                and not callback.get('requires_world_admission'), key + ': invalid equipped head gate')
    native = selector.get('native')
    if native is not None:
        fields(native, {'position', 'ordinal', 'appearance'},
               {'position', 'ordinal', 'appearance'}, key + ': native selector')
        position(native['position'], key + ': native selector')
        require(integer(native['ordinal'], 0, 255)
                and integer(native['appearance'], 1, 65535), key + ': invalid native selector')
    require(type(callback.get('opening_only', False)) is bool, key + ': invalid opening_only')
    for field in ('reversible', 'return_on_failure'):
        require(type(callback[field]) is bool, key + ': invalid ' + field)
    lever = callback.get('lever')
    if lever is not None:
        require(isinstance(lever, list) and len(lever) == 2 and lever[0] != lever[1]
                and all(integer(value, 0, 65535) for value in lever) and callback['trigger'] == 'use',
                key + ': invalid lever')
    if callback.get('teleport') is not None:
        position(callback['teleport'], key + ': teleport')
    remote = callback.get('remote_teleport')
    if remote is not None:
        fields(remote, {'position', 'appearance', 'destination'},
               {'position', 'appearance', 'destination'}, key + ': remote teleport')
        position(remote['position'], key + ': remote object')
        position(remote['destination'], key + ': remote destination')
        require(integer(remote['appearance'], 1, 65535)
                and callback['trigger'] == 'step_in' and callback['storage']
                and all(entry.get('read_only', False) for entry in callback['storage']),
                key + ': remote teleport requires a read-only STEP gate')
    if callback.get('facing') is not None:
        require(integer(callback['facing'], 0, 3) and callback.get('teleport') is not None,
                key + ': invalid facing')
    if callback.get('failure_teleport') is not None:
        position(callback['failure_teleport'], key + ': failure_teleport')
        require(callback['trigger'] == 'step_in' and callback['return_on_failure'],
                key + ': failure teleport requires a returning STEP')
    for field in ('passages', 'storage', 'offerings'):
        require(isinstance(callback[field], list) and len(callback[field]) <= MAX_EFFECTS,
                key + ': invalid or excessive ' + field)
    seen = set()
    operations = callback.get('state_operations', [])
    require(isinstance(operations, list) and len(operations) <= MAX_EFFECTS,
            key + ': invalid clock operations')
    for operation in operations:
        fields(operation, {'track', 'from', 'effect'}, {'track', 'from', 'effect'}, key + ': clock')
        window = operation['from']
        fields(window, {'kind', 'seconds'}, {'kind', 'seconds'}, key + ': clock window')
        require(valid_key(operation['track']) and operation['track'] not in seen
                and window['kind'] == 'elapsed_at_least' and integer(window['seconds'], 1, 31622400)
                and operation['effect'] in ({'kind': 'set_now'}, {'kind': 'add', 'value': 0}),
                key + ': invalid cooldown')
        seen.add(operation['track'])
    achievements = callback.get('achievements', [])
    require(isinstance(achievements, list) and len(achievements) <= MAX_EFFECTS
            and all(valid_key(entry) and entry.startswith('oteryn:achievement/')
                    for entry in achievements), key + ': invalid achievements')
    for storage in callback['storage']:
        fields(storage, {'track', 'minimum', 'maximum', 'set'},
               {'track', 'minimum', 'maximum', 'set', 'preserve', 'read_only', 'increment', 'at_least', 'set_if'}, key + ': storage')
        require(valid_key(storage['track']) and storage['track'] not in seen, key + ': duplicate or invalid track')
        seen.add(storage['track'])
        require(all(integer(storage[field], -(2 ** 63), 2 ** 63 - 1) for field in ('minimum', 'maximum', 'set'))
                and storage['minimum'] <= storage['maximum'], key + ': invalid storage range')
        require(type(storage.get('preserve', False)) is bool, key + ': invalid preserve')
        require(type(storage.get('increment', False)) is bool, key + ': invalid increment')
        if storage.get('increment', False):
            paired_debit = (callback.get('opening_only') is True and callback.get('teleport') is not None
                            and isinstance(callback.get('effects'), dict)
                            and callback['effects'].get('paired_transform') is not None
                            and storage['set'] < 0 <= storage['minimum'] + storage['set'])
            require((storage['set'] > 0 or paired_debit) and not storage.get('preserve', False)
                    and not storage.get('read_only', False)
                    and callback.get('native_rule') is None
                    and storage['maximum'] <= 2 ** 63 - 1 - storage['set'], key + ': invalid increment')
        require(type(storage.get('at_least', False)) is bool, key + ': invalid at_least')
        if storage.get('at_least', False):
            require(not storage.get('preserve', False) and not storage.get('increment', False)
                    and callback.get('native_rule') is None, key + ': invalid at_least')
        if storage.get('set_if') is not None:
            require(integer(storage['set_if'], storage['minimum'], storage['maximum'])
                    and not storage.get('preserve', False) and not storage.get('read_only', False)
                    and not storage.get('increment', False) and not storage.get('at_least', False)
                    and callback.get('native_rule') is None, key + ': invalid conditional set')
        require(type(storage.get('read_only', False)) is bool, key + ': invalid read_only')
    initials = callback.get('track_initials', {})
    require(isinstance(initials, dict) and all(
        integer(initial, -(2 ** 63), 2 ** 63 - 1) and callback.get('native_rule') is None
        and any(storage['track'] == track and not storage.get('preserve')
                and initial <= max(storage['maximum'], storage['set']) for storage in callback['storage'])
        for track, initial in initials.items()
    ), key + ': invalid track initials')
    validate_world_requirements(callback, key)
    if any(entry.get('read_only', False) for entry in callback['storage']):
        require(all(entry.get('read_only', False) and not entry.get('preserve', False)
                    for entry in callback['storage'])
                and not (callback['trigger'] == 'step_in' and not callback['return_on_failure'])
                and callback.get('teleport') is not None
                and not callback.get('lever') and not callback['passages']
                and not callback['offerings'] and not callback.get('item_on_target')
                and callback.get('minimum_level') is None and callback.get('experience') is None
                and callback.get('monk_reward') is None and callback.get('native_rule') is None,
                key + ': invalid read-only callback')
    seen = set()
    for passage in callback['passages']:
        fields(passage, {'position', 'appearance'}, {'position', 'appearance', 'replacement', 'require_state', 'create_on_close'}, key + ': passage')
        location = position(passage['position'], key + ': passage')
        require(location not in seen and integer(passage['appearance'], 0, 65535), key + ': invalid or duplicate passage')
        seen.add(location)
        nullable_id(passage.get('replacement'), key + ': passage replacement')
        require(type(passage.get('require_state', False)) is bool, key + ': invalid passage state guard')
        if passage.get('require_state', False):
            require(callback['trigger'] == 'use' and callback.get('lever') is not None
                    and callback['reversible'] and passage.get('replacement') is None,
                    key + ': passage state guard requires a reversible removal lever')
        create = passage.get('create_on_close')
        if create is not None:
            require(integer(create, 1, 65535) and create != passage['appearance']
                    and passage.get('replacement') is None and len(callback['passages']) == 1
                    and callback.get('lever') is not None and callback['reversible']
                    and not callback['storage'] and callback.get('teleport') is None
                    and callback.get('item_on_target') is None and not callback['offerings']
                    and not callback.get('effects') and callback.get('experience') is None
                    and callback.get('monk_reward') is None and callback.get('success_message') is None,
                    key + ': invalid asymmetric wall')
    seen = set()
    for offering in callback['offerings']:
        fields(offering, {'position', 'item', 'count'}, {'position', 'item', 'count'}, key + ': offering')
        location = position(offering['position'], key + ': offering')
        require(location not in seen and valid_key(offering['item']) and integer(offering['count'], 1, 100)
                and bool(callback['storage']), key + ': invalid or duplicate offering')
        seen.add(location)
    item = callback.get('item_on_target')
    if item is not None:
        fields(item, {'item', 'count'}, {'item', 'count', 'replacement', 'target_replacement', 'reusable', 'alternatives', 'on_step', 'selected_instance'}, key + ': item_on_target')
        selected = item.get('selected_instance', False)
        require(type(selected) is bool and (not selected or (
            callback['trigger'] == 'use' and callback.get('requires_world_admission') is True
            and callback['selector'].get('native') is not None)), key + ': invalid selected tool')
        automatic = item.get('on_step', False)
        require(type(automatic) is bool, key + ': invalid automatic STEP input')
        trigger_matches = (callback['trigger'] == 'use' and not automatic) or (
            callback['trigger'] == 'step_in' and automatic
            and callback.get('requires_world_admission') is True
            and callback['selector'].get('native') is not None
            and not item.get('reusable', False) and item.get('replacement') is None
            and item.get('target_replacement') is None)
        require(valid_key(item['item']) and integer(item['count'], 1, 100)
                and bool(callback['storage']) and trigger_matches, key + ': invalid item_on_target')
        if item.get('replacement') is not None:
            require(valid_key(item['replacement']) and item['count'] == 1, key + ': invalid item replacement')
        require(type(item.get('reusable', False)) is bool, key + ': invalid reusable')
        require(not item.get('reusable', False) or item['count'] == 1
                and item.get('replacement') is None, key + ': invalid reusable replacement')
        alternatives = item.get('alternatives', [])
        require(isinstance(alternatives, list) and len(alternatives) <= 3
                and all(valid_key(value) and value != item['item'] for value in alternatives)
                and len(set(alternatives)) == len(alternatives), key + ': invalid alternatives')
        nullable_id(item.get('target_replacement'), key + ': target replacement')
        require(item.get('target_replacement') != 0, key + ': zero target replacement')
    if callback.get('minimum_level') is not None:
        require(integer(callback['minimum_level'], 1, 2 ** 32 - 1) and bool(callback['storage']), key + ': invalid minimum_level')
    if callback.get('experience') is not None:
        require(integer(callback['experience'], 1, 100_000_000), key + ': invalid experience')
    require(callback.get('monk_reward') is None, key + ': Monk rewards are outside batch four')
    text_message(callback.get('failure_message'), key + ': failure_message')
    text_message(callback.get('success_message'), key + ': success_message')
    provenance(callback['sources'], key, outfit=isinstance(callback.get('effects'), dict) and callback['effects'].get('outfit_reward') is not None)
    validate_native(callback, key)
    validate_effects(callback, key)


def source_only(value, context):
    if isinstance(value, dict):
        for key, nested in value.items():
            if key == 'runtime_admission':
                require(nested is False, context + ': runtime_admission must be false')
            source_only(nested, context + '/' + key)
    elif isinstance(value, list):
        for index, nested in enumerate(value):
            source_only(nested, context + '/' + str(index))


def select_quests(root, selected=None, available=False):
    """Choose an explicit scope without weakening the default whole-batch gate."""
    require(type(available) is bool, 'available must be a boolean')
    require(not (available and selected is not None), 'selected and available are mutually exclusive')
    directory = Path(root) / INPUT_DIRECTORY
    actual = {path.name for path in directory.glob('*.json')}
    expected = {name + '.json' for name in QUEST_ORDER}
    if selected is None and not available:
        require(actual == expected, f'batch four requires exactly {len(QUEST_ORDER)} named inputs; missing=' +
                ','.join(sorted(expected - actual)) + '; foreign=' + ','.join(sorted(actual - expected)))
        return QUEST_ORDER
    require(actual <= expected, 'foreign batch-four input names: ' + ','.join(sorted(actual - expected)))
    if available:
        require(actual, 'available mode requires at least one named input')
        requested = {Path(name).stem for name in actual}
    else:
        require(isinstance(selected, (list, tuple)) and selected
                and all(isinstance(name, str) for name in selected),
                'selected must be a nonempty list or tuple of quest names')
        require(all(name in QUEST_ORDER for name in selected), 'selected contains a foreign quest name')
        require(len(selected) == len(set(selected)), 'selected contains duplicate quest names')
        requested = set(selected)
        missing = {name + '.json' for name in requested} - actual
        require(not missing, 'missing selected inputs: ' + ','.join(sorted(missing)))
    # Input argument order and filesystem enumeration must not change emission.
    return tuple(name for name in QUEST_ORDER if name in requested)


def load_packets(root, selected=None, available=False):
    directory = Path(root) / INPUT_DIRECTORY
    names = select_quests(root, selected=selected, available=available)
    packets = []
    all_keys = set()
    for name in names:
        packet = read(directory / (name + '.json'))
        fields(packet, PACKET_FIELDS, PACKET_FIELDS, name)
        require(type(packet['schema']) is int and packet['schema'] == 1 and packet['quest_directory'] == name,
                name + ': schema or quest_directory mismatch')
        require(packet['source_repository_revision'] == SOURCE_REVISION, name + ': incorrect source repository revision')
        for field in ('callbacks', 'runtime_exclusions', 'step_inventory', 'preserved_claims'):
            require(isinstance(packet[field], list) and all(isinstance(row, dict) for row in packet[field]),
                    name + ': ' + field + ' must be an object list')
        own_keys = set()
        for callback in packet['callbacks']:
            validate_callback(callback, name)
            key = callback['key']
            require(key not in all_keys, 'duplicate batch callback key: ' + key)
            own_keys.add(key)
            all_keys.add(key)
        excluded = set()
        for exclusion in packet['runtime_exclusions']:
            fields(exclusion, {'key', 'reason', 'question'}, {'key', 'reason', 'question'}, name + ': exclusion')
            key = exclusion['key']
            require(isinstance(key, str) and key in own_keys and key not in excluded,
                    name + ': duplicate or unmatched exclusion key')
            require(all(isinstance(exclusion[field], str) and exclusion[field].strip() for field in ('reason', 'question')),
                    name + ': exclusion needs reason and question')
            excluded.add(key)
        npc = packet['npc_source']
        require(isinstance(npc, dict) and npc.get('runtime_admission') is False,
                name + ': NPC source requires runtime_admission false')
        source_only(npc, name + ': npc_source')
        packets.append(packet)
    return packets


def expected_files(root, selected=None, available=False):
    root = Path(root)
    packets = load_packets(root, selected=selected, available=available)
    seed = read(root / CALLBACK_OUTPUT)
    fields(seed, {'schema', 'callbacks'}, {'schema', 'callbacks'}, 'existing world callbacks')
    require(type(seed['schema']) is int and seed['schema'] == 1 and isinstance(seed['callbacks'], list),
            'existing world callbacks: invalid schema')
    authored = {callback['key']: callback for packet in packets for callback in packet['callbacks']}
    existing_keys = set()
    retained = []
    for callback in seed['callbacks']:
        require(isinstance(callback, dict) and isinstance(callback.get('key'), str), 'invalid existing callback')
        key = callback['key']
        require(key not in existing_keys, 'duplicate existing callback key: ' + key)
        existing_keys.add(key)
        if key in authored:
            require(callback.get('quest') == authored[key]['quest'], 'foreign existing callback key: ' + key)
        else:
            retained.append(copy.deepcopy(callback))
    merged = copy.deepcopy(seed)
    merged['callbacks'] = retained
    outputs = {}
    for packet in packets:
        excluded = {row['key'] for row in packet['runtime_exclusions']}
        merged['callbacks'].extend(copy.deepcopy(callback) for callback in packet['callbacks'] if callback['key'] not in excluded)
        outputs[NPC_OUTPUT_DIRECTORY / (packet['quest_directory'] + '.json')] = encoded(packet['npc_source'])
    require(len(merged['callbacks']) <= MAX_CALLBACKS, f'callback cap is {MAX_CALLBACKS}, reserving one dynamic altar')
    merged['callbacks'].sort(key=lambda callback: callback['key'])
    outputs[CALLBACK_OUTPUT] = encoded(merged)
    return outputs


def unnatural_selection_journey():
    """Build the bounded skull and mainland dialogue programme at the pinned source."""
    quest = QUEST_OWNERS['unnatural_selection']
    prefix = 'oteryn:quest-progress/quest/u8_54/unnatural_selection/'
    script = 'data-global/scripts/quests/unnatural_selection/movements_mission2_all_around_the_world.lua'
    # Stage numbers are both the donor position table keys and the required Mission02 values.
    viewpoints = (
        ('2-5', [(33263, 31834, 1)]),
        ('6-9', [(32711, 31668, 1)]),
        ('10-13', [(32537, 31772, 1)]),
        ('14-17', [(33216, 32450, 1)]),
        ('18-38', [(x, y, 2) for x in range(33149, 33154) for y in range(32841, 32846)
                   if x in (33149, 33153) or y in (32841, 32845)]),
        ('39-48', [(32588, 32801, 4), (32580, 32743, 4), (32628, 32745, 4),
                   (32629, 32745, 4), (32689, 32742, 4)]),
        ('49-52', [(32346, 32808, 2)]),
        ('53-56', [(32789, 31238, 3)]),
        ('57-60', [(32236, 31096, 2)]),
        ('61-64', [(32344, 32265, 0)]),
        ('65-68', [(32316, 31752, 0)]),
    )
    # Oteryn-authored lines retain the donor's distinct observations per stop.
    observations = (
        'You raise the skull to the lookout without reaching for the telescope.',
        'You lift the skull for a glimpse of the elven town through the leaves.',
        'Thanita looks puzzled as you raise the skull for a look around.',
        'You raise the skull again, accustomed to the curious looks by now.',
        'You show the skull the view and hurry down before the sun burns you.',
        'You hold up the skull. The view will do after that climb.',
        'You give the skull a view from high enough to satisfy Lazaran.',
        'You hold up the skull at this accessible lookout. It will have to do.',
        'You let the skull take in the snowy horizon before your fingers freeze.',
        'You raise the skull at one of the highest points you have found.',
        'You finish with a view worthy of the Queen. Time to return to Lazaran.',
    )

    def storage(name, before, after):
        state = {'track': prefix + name, 'minimum': before, 'maximum': before, 'set': after}
        if before == after:
            state['preserve'] = True
        return state

    def item(appearance, count=1):
        return {'item': f'oteryn:item.tibia.i{appearance}', 'count': count}

    def reward(appearance):
        return {**item(appearance), 'contents': []}

    def pos(cell):
        x, y, z = cell
        return {'x': x, 'y': y, 'floor': -z}

    def world_callback(name, trigger, cell, effects, sources, states, **options):
        return {
            'key': f'oteryn:quest-callback/unnatural-selection-{name}',
            'quest': quest, 'trigger': trigger,
            'selector': {'position': pos(cell), 'unique': None, 'action': None,
                         'appearance': None, 'ordinal': 0},
            'lever': None, 'reversible': False, 'passages': [], 'teleport': None,
            'storage': states, 'offerings': [], 'item_on_target': None,
            'return_on_failure': False, 'failure_message': None,
            'effects': effects, 'sources': sources, 'requires_world_admission': True, **options,
        }

    world = []
    for stage, ((lines, positions), observation) in enumerate(zip(viewpoints, observations, strict=True), 1):
        for offset in range(0, len(positions), 8):
            cells = positions[offset:offset + 8]
            row = world_callback(
                f'view-{stage:02}-{offset // 8 + 1}', 'step_in', cells[0],
                {'player_speech': observation},
                [f'{SOURCE_PREFIX}{script}:{lines}', f'{SOURCE_PREFIX}{script}:73-96'],
                [storage('mission02', stage, stage + 1)], present=[item(10159)],
            )
            if len(cells) > 1:
                row['selector']['position_aliases'] = [pos(cell) for cell in cells[1:]]
            world.append(row)

    skull = world_callback(
        'skull', 'use', (33054, 31312, 8),
        {'item_reward': reward(10159), 'player_speech': 'You retrieve the skull from the bones.'},
        [f'{SOURCE_PREFIX}data-global/startup/tables/corpse.lua:69-73',
         f'{SOURCE_PREFIX}data-global/scripts/actions/other/others/quest_system2.lua:119-127'],
        [storage('mission01', 1, 2)],
    )
    # The shipped pile is the exact top-level object cited by the startup table.
    skull['selector'].update(appearance=10205, ordinal=2)
    world.append(skull)

    npc = []
    offers = []

    def talk(who, name, keyword, topic, next_topic, states, text, lines, **options):
        dialogue = {
            'npc': f'oteryn:npc.{who}', 'keywords': [keyword],
            'topic': topic, 'next_topic': next_topic, 'storage': states, 'reply': [text],
        }
        if all(state.get('preserve') for state in states):
            offers.append({**dialogue, **options})
            return
        npc.append({
            'key': f'oteryn:quest-reward/unnatural-selection/{name}', 'quest': quest,
            **dialogue, 'take': [], 'give': None, 'outfit': None, 'achievement': None,
            'sources': [f'{SOURCE_PREFIX}data-global/npc/{who}.lua:{lines}'], **options,
        })

    frontier = [{'track': 'oteryn:quest-progress/quest/u8_54/the_new_frontier/mission03',
                 'minimum': 3, 'maximum': 3}]
    # The catalogue normalizes the donor's unset storage (-1) to zero.
    for name, word, source_topic, target_topic, line, response in (
        ('help', 'help', 0, 11, '111-113', 'Do you want to help the tribe?'),
        ('help-yes', 'yes', 11, 12, '165-166', 'Ask about the mission.'),
        ('skull-offer', 'mission', 12, 1, '67-74', 'Find the skull of our first leader.'),
    ):
        talk('lazaran', name, word, source_topic, target_topic,
             [storage('questline', 0, 0)], response, line, requires=frontier)
    talk('lazaran', 'skull-accept', 'yes', 1, 0,
         [storage('questline', 0, 1), storage('mission01', 0, 1)],
         'Bring back the skull from the orc fortress.', '114-119', requires=frontier)
    for name, stage, topic, prompt, offer_lines in (
        ('skull-return', 1, 2, 'Have you found the skull?', '75-77'),
        ('sightseeing-start', 2, 3, 'Will you carry the skull to see the world?', '78-84'),
        ('sightseeing-return', 3, 4, 'Have you visited every viewpoint?', '85-87'),
        ('dance-offer', 4, 5, 'Will you help us prepare for the hunt?', '88-90'),
    ):
        talk('lazaran', f'{name}-offer', 'mission', 0, topic,
             [storage('questline', stage, stage)], prompt, offer_lines)
    talk('lazaran', 'skull-turn-in', 'yes', 2, 0,
         [storage('questline', 1, 2), {**storage('mission01', 1, 3), 'maximum': 2}],
         'Thank you for returning the skull.', '120-130', take=[item(10159)],
         failure_reply=['Bring the skull first.'])
    talk('lazaran', 'sightseeing-start', 'yes', 3, 0,
         [storage('questline', 2, 3), storage('mission02', 0, 1)],
         'Take the skull with you to each viewpoint.', '131-135', give=reward(10159))
    talk('lazaran', 'sightseeing-return', 'yes', 4, 0,
         [storage('questline', 3, 4), storage('mission02', 12, 13)],
         'Thank you for showing us the world.', '136-146', take=[item(10159)],
         failure_reply=['Visit every viewpoint with the skull before returning.'])
    talk('lazaran', 'dance-handoff', 'yes', 5, 0,
         [storage('questline', 4, 5), storage('mission03', 0, 1)],
         'Speak with Ulala about the hunt.', '147-151')
    talk('ulala', 'dance-offer', 'mission', 0, 1, [storage('questline', 5, 5)],
         'Ask about Krunus before dancing at the altar.', '60-67')
    talk('ulala', 'dance-start', 'krunus', 1, 0,
         [storage('questline', 5, 6), storage('mission03', 1, 2), storage('dance_status', 0, 1)],
         'You may begin the dance at the altar.', '110-115')
    talk('ulala', 'sacrifice-start', 'mission', 0, 0,
         [storage('questline', 7, 8), storage('mission04', 0, 1)],
         'Bring five each of orc teeth, minotaur leather, and lizard leather.', '71-79')
    talk('ulala', 'sacrifice-offer', 'mission', 0, 2, [storage('questline', 8, 8)],
         'Have you brought the offerings?', '80-82')
    talk('ulala', 'sacrifice-return', 'yes', 2, 0,
         [storage('questline', 8, 9), storage('mission04', 1, 2)],
         'Thank you. I will make the offering.', '117-130',
         take=[item(10196, 5), item(5878, 5), item(5876, 5)],
         failure_reply=['Bring all three offerings first.'])
    talk('ulala', 'crystal-start', 'mission', 0, 0,
         [storage('questline', 9, 10), storage('mission05', 0, 1)],
         'Find the crystal of Fasuon.', '83-91')
    talk('ulala', 'crystal-report', 'mission', 0, 0,
         [storage('questline', 11, 12), storage('mission05', 2, 3)],
         'Thank you for visiting the crystal.', '95-99')
    talk('ulala', 'firewater-handoff', 'mission', 0, 0,
         [storage('questline', 12, 13), storage('mission06', 0, 1)],
         'Tell Lazaran that the gods are pleased.', '100-107')
    talk('lazaran', 'firewater-start', 'mission', 0, 0,
         [storage('questline', 13, 14), storage('mission06', 1, 2)],
         'Bring a pot of beer for the celebration.', '91-99')
    talk('lazaran', 'firewater-offer', 'mission', 0, 6, [storage('questline', 14, 14)],
         'Did you bring the pot of beer?', '100-102')
    talk('lazaran', 'firewater-return', 'yes', 6, 0,
         [storage('questline', 14, 15), storage('mission06', 2, 3)],
         'Thank you for the beer. Take this Tribal Crest.', '152-162',
         take=[{**item(3465), 'fluid_subtype': 3}], give=reward(10198), completes=True,
         failure_reply=['Bring a pot filled with beer.'])
    return {
        Path('content/quests/world-callbacks/unnatural-selection-journey.json'):
            encoded({'schema': 1, 'callbacks': sorted(world, key=lambda row: row['key'])}),
        Path('content/quests/npc-callbacks/unnatural-selection-journey.json'):
            encoded({'schema': 1, 'tracks': [], 'callbacks': sorted(npc, key=lambda row: row['key'])}),
        Path('content/quests/npc-offers/unnatural-selection-journey.json'):
            encoded({'schema': 1, 'offers': sorted(
                offers, key=lambda row: (row['npc'], row['topic'], row['storage'][0]['minimum'])
            )}),
    }


def generate(root, check=False, selected=None, available=False, journey=False):
    """Validate the entire chosen scope before touching generated destinations."""
    root = Path(root)
    outputs = (unnatural_selection_journey() if journey
               else expected_files(root, selected=selected, available=available))
    changed = [path for path, text in outputs.items()
               if not (root / path).exists() or (root / path).read_bytes() != text.encode('utf-8')]
    if check:
        require(not changed, 'stale batch-four outputs: ' + ', '.join(path.as_posix() for path in changed))
        return []
    for relative in changed:
        path = root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(outputs[relative], encoding='utf-8', newline='\n')
    return [path.as_posix() for path in changed]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument('--check', action='store_true')
    scope = parser.add_mutually_exclusive_group()
    scope.add_argument('--quests', nargs='+', metavar='QUEST', help='regenerate only these allowlisted quest inputs')
    scope.add_argument('--available', action='store_true', help='regenerate all present allowlisted inputs (at least one)')
    scope.add_argument('--unnatural-selection-journey', action='store_true',
                       help='generate the separate Unnatural Selection journey files')
    args = parser.parse_args(argv)
    try:
        names = (['unnatural_selection'] if args.unnatural_selection_journey
                 else select_quests(args.root, selected=args.quests, available=args.available))
        changed = generate(args.root, check=args.check, selected=args.quests,
                           available=args.available, journey=args.unnatural_selection_journey)
    except (OSError, ValueError) as error:
        print('quest_batch4: ' + str(error), file=sys.stderr)
        return 1
    print(f'quest_batch4: {len(names)} source packets validated; {len(changed)} generated files changed')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())

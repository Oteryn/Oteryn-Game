"""Author the ARENA1 A4 attacks in the native Creature provider.

The qualitative kits are the retained W17 TibiaWiki/TibiaQA evidence. The wave-0
damage caps are the ARENA1 values. The native cadence, ranges and ordinary roll
bounds are Oteryn choices where that evidence does not expose numbers.
"""

# The observed shapes resemble Energy Wave and Great Fire Wave (TibiaQA 26092).
# Crystal energy_wave.lua:44 and great_fire_wave.lua:30 supply the masks.
ICE_WAVE = {
    'shape': 'Matrix', 'north': ['xxx', 'xxx', 'xxx', '.x.', '.C.'],
    'diagonal': ['xxx..', 'xxx..', 'xxx..', '...x.', '....C'],
}
STRONG_ICE_WAVE = {
    'shape': 'Matrix', 'north': ['xxxxx', 'xxxxx', '.xxx.', '.xxx.', '..C..'],
    'diagonal': ['.....x.', '....xx.', '...xxx.', '..xxxx.', '.xxxxx.', 'xxxxxx.', '......C'],
}
FIRE_CHAIN = {
    # Crystal data-global/scripts/spells/monster/fire_chain.lua:6-10.
    'max_targets': 3, 'range_tiles': 3, 'backtracking': False, 'target_filter': 'players',
}
WALLS = (2128, 2129, 2130, 10181, 10182)


def matrix(radius, include):
    return {'shape': 'Matrix', 'north': [
        ''.join('C' if x == y == 0 else 'x' if include(x, y) else '.'
                for x in range(-radius, radius + 1))
        for y in range(-radius, radius + 1)
    ]}


def beam(length):
    return {'shape': 'Beam', 'length_tiles': length, 'spread_tiles': 0}


def circle(radius):
    return {'shape': 'Circle', 'radius_tiles': radius}


# Damage entries are (ability, element, interval in ms, target range, area).
# A range of zero on an area centres it on the caster. Beams and waves are
# directional. The other targeted shapes centre on the selected participant.
KITS = {
    'domestikion': (150, 1, 2, (
        ('energy-bomb', 'energy', 6000, 2, matrix(1, lambda _, __: True)),
        ('holy-beam', 'holy', 8000, 0, beam(3)),
        ('life-drain', 'life_drain', 4000, 2, None),
        ('mana-drain', 'mana_drain', 6000, 2, None),
    )),
    'hoodinion': (300, 4, 4, (
        ('ice-missile', 'ice', 2000, 7, None),
        ('fire-chain', 'fire', 6000, 7, None),
        ('ice-burst', 'ice', 8000, 7, matrix(5, lambda x, y: abs(x) + abs(y) <= 5)),
        ('ice-wave', 'ice', 6000, 0, ICE_WAVE),
        ('strong-ice-wave', 'ice', 10000, 0, STRONG_ICE_WAVE),
    )),
    'mearidion': (250, 4, 5, (
        ('death-missile', 'death', 2000, 7, None),
        ('death-explosion', 'death', 6000, 7, circle(1)),
        ('death-beam', 'death', 8000, 0, beam(7)),
    )),
    'murmillion': (80, 1, 2, (
        ('physical-beam', 'physical', 6000, 0, beam(3)),
        ('physical-bomb', 'physical', 8000, 0, circle(3)),
    )),
    'scissorion': (220, 1, 2, (
        ('poison-hit', 'earth', 4000, 2, None),
    )),
}

DIRECTIONAL = {'holy-beam', 'ice-wave', 'strong-ice-wave', 'death-beam', 'physical-beam'}


def reference(family, species, name):
    return {'family': family, 'key': f'oteryn:{family.lower()}.creature.{species}.{name}',
            'revision': 'definition-r1'}


def profile(target, body):
    return {'target': target, 'data': {'kind': target['family'], 'profile': body}}


def sorted_members(rows, field):
    return sorted(rows, key=lambda row: (row[field]['family'], row[field]['key'], row[field]['revision']))


def bind_drome_combat(creatures):
    native = {row['profile']['target']['key']: row for row in creatures['records']}
    for species in KITS:
        creature = native['oteryn:creature.' + species]
        bind_drome_creature(species, creature)


def bind_drome_creature(species, creature):
    cap, distance, clear_radius, attacks = KITS[species]
    closure = creature['attack_definitions']
    records = [row for row in closure['records'] if row['identity']['family'] in ('Behavior', 'Creature')]
    profiles = [creature['behavior'], creature['profile']]
    behavior = creature['behavior']['data']['profile']
    body = creature['profile']['data']['profile']
    schedule = []
    behavior['attacks'] = schedule
    # Murmillion's ten-second paralyze and Scissorion's visibility have
    # exact-run condition owners, independent of the generic spell clock.
    behavior.pop('defenses', None)
    behavior['targeting']['target_distance_tiles'] = distance
    body['abilities'] = []
    if species == 'scissorion':
        body['details']['critical_chance_ppm'] = 100_000
    for name, element, interval, reach, area in (('melee', 'physical', 2000, 1, None), *attacks):
        ability = reference('Ability', species, name)
        effect = reference('Effect', species, name)
        formula = reference('Formula', species, name)
        details = {
            'kind': 'Melee' if name == 'melee' else 'Spell',
            'range_tiles': reach,
            'needs_target': reach > 0,
            'needs_direction': name in DIRECTIONAL,
            'effects': [{'kind': 'Executable', 'effect': effect}],
        }
        if area is not None:
            details['area'] = area
        if name == 'fire-chain':
            details['chain'] = FIRE_CHAIN
        # The poison critical adds 25%, reaching the same wave-0 cap.
        maximum = cap * 4 // 5 if name == 'poison-hit' else cap
        damage = {'damage_type': element}
        if name == 'melee':
            damage['mitigated_by'] = ['Armor', 'Shield']
        profiles.extend((
            profile(ability, {'details': details}),
            profile(effect, damage),
            profile(formula, {'formula': 'Range', 'minimum': maximum // 2, 'maximum': maximum}),
        ))
        records.extend((
            {'identity': ability, 'kind': 'Ability', 'effects': [effect]},
            {'identity': effect, 'kind': 'Effect', 'effect_family': 'Damage',
             'formula': formula, 'client_projection': 'ServerOnly'},
            {'identity': formula, 'kind': 'Formula'},
        ))
        schedule.append({'ability': ability, 'interval_ms': interval, 'chance_ppm': 1_000_000})
        body['abilities'].append(ability)

    clear = reference('Ability', species, 'clear-fields')
    clear_profile = profile(clear, {'details': {
        'kind': 'Spell', 'range_tiles': 0, 'needs_target': False, 'needs_direction': False,
        'area': circle(clear_radius),
        'effects': [{'kind': 'Inline', 'effect': {
            'key': reference('Effect', species, 'clear-fields')['key'],
            'operation': {
                'operation': 'RemoveItems', 'selection': 'FirstListedPerTile',
                'items': [{'family': 'Item', 'key': f'oteryn:item.tibia.i{item}',
                           'revision': 'definition-r1'} for item in WALLS],
            },
        }}],
    }})
    schedule.append({'ability': clear, 'interval_ms': 4000, 'chance_ppm': 1_000_000})
    body['abilities'].append(clear)
    body['abilities'].sort(key=lambda ability: ability['key'])
    records.append({'identity': clear, 'kind': 'Ability', 'effects': []})
    profiles.append(clear_profile)
    creature['source_item_abilities'] = [clear_profile]
    closure['records'] = sorted_members(records, 'identity')
    closure['profiles'] = sorted_members(profiles, 'target')


def prey_model_profiles(root, profiles):
    """Reconstruct the archived model bodies for Drome-only native attacks."""
    import json
    from copy import deepcopy

    from bind_monster_source_definitions import bind_attack_definitions

    candidates = {
        row['profile']['target']['key']: row
        for row in profiles['records']
        if row['profile']['target']['key'].removeprefix('oteryn:creature.') in KITS
        and row.get('source_item_abilities')
    }
    if not candidates:
        return profiles
    declarations = json.loads((root / 'content/world/definitions/declarations.json').read_bytes())
    authored = {row['target']['key']: row for row in declarations['authoring_profiles']}
    originals = {}
    for key, creature in candidates.items():
        original = deepcopy(creature)
        if original.get('monster_melee'):
            raise ValueError(f'Drome creature {key} participates in the Prey combat model')
        body = original['profile']['data']['profile']
        eligibility = body['details']['system_eligibility']
        if any(eligibility.get(flag) for flag in ('prey', 'exclusive_prey', 'reward_boss')):
            raise ValueError(f'Drome creature {key} participates in the Prey roster')
        predecessor = authored[key]['data']['profile']
        if 'abilities' in predecessor:
            body['abilities'] = predecessor['abilities']
        else:
            body.pop('abilities', None)
        body['details']['critical_chance_ppm'] = predecessor['details']['critical_chance_ppm']
        original['behavior'] = authored[creature['behavior']['target']['key']]
        del original['source_item_abilities']
        originals[key] = original
    bind_attack_definitions(root, {'records': list(originals.values())})
    for key, original in originals.items():
        qualified = deepcopy(original)
        bind_drome_creature(key.removeprefix('oteryn:creature.'), qualified)
        if qualified != candidates[key]:
            raise ValueError(f'Drome creature {key} has an unexpected native overlay')
    return {**profiles, 'records': [
        originals.get(row['profile']['target']['key'], row) for row in profiles['records']
    ]}

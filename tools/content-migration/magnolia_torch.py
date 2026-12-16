"""Publish the portable lit torch used in Magnolia's north wall escape."""
import copy
from decimal import Decimal
import json

import authored_static_item_constructors as static
from boss_conditional_item_reference import definition

KEY = 'oteryn:item.tibia.i54610'
QUEST = 'oteryn:quest.authored.shards_of_a_broken_moon_quest'
WIKI_REVISION = 1205301


def known(value):
    return {'state': 'KNOWN', 'value': value}


def constructor(root):
    appearance, bindings, _ = static.facts(root)
    appearance = appearance[54610]
    flags = appearance['flags']
    if (appearance['name'] != 'lit torch' or flags.get('clothes.slot') != 10
            or not all(flags.get(f'flags.{flag}') for flag in ('take', 'usable', 'multiuse', 'light'))
            or any(flags.get(f'flags.{flag}') for flag in ('unmove', 'cumulative', 'container', 'expire'))
            or any(row['external_id'] == '54610' for row in bindings)):
        raise ValueError('Magnolia torch appearance or binding changed')
    items = json.loads((root / 'imports/tibiawiki/facts/items-stats.json').read_bytes())
    # The admitted torch's wiki record carries its canonical key (source_relocations.WIKI_REKEYS).
    observation, = [row for row in items['records']['oteryn:item.tibia.i54610']['observations']
                    if row['revision_id'] == WIKI_REVISION and row['page_id'] == 110916]
    fields = observation['fields']
    weight = int(Decimal(fields['weight']) * 100)
    # Crystal 201189f8 data/items/items.xml:90226–90229 agrees on name and weight.
    if weight != 500 or fields['slot'] != 'Extra Slot':
        raise ValueError('Magnolia torch physical facts changed')
    declaration = definition(KEY)
    declaration.update(materializable=True, stack_class='NonStackable')
    canonical = static.definitions(root)
    declaration['semantics'].update(
        physical=known({'movable': known(True), 'pickupable': known(True), 'weight': known(weight)}),
        stack=known({'stackable': known(False), 'stack_max': {'state': 'NOT_APPLICABLE'}}),
        presentation=known({'name': known(appearance['name']), 'description': {'state': 'UNKNOWN'}}),
        equipment=copy.deepcopy(canonical['oteryn:item.tibia.i38844']['semantics']['equipment']),
        container={'state': 'NOT_APPLICABLE'},
        charges={'state': 'NOT_APPLICABLE'},
        temporal={'state': 'NOT_APPLICABLE'},
    )
    # Crystal 201189f8 items.xml:90226-90229 gives the torch no moveevent, so
    # no level or vocation gate (equipment-eligibility-facts.json rule).
    for pattern in declaration['semantics']['equipment']['value']['patterns']['value']:
        pattern.update(level=known(0), vocations=known([]))
    recipe = static.quest_definitions(root)[QUEST]
    return declaration, {
        'schema': 'OTERYN_AUTHORED_STATIC_ITEM_CONSTRUCTORS/v1',
        'basis': 'CHOSEN_OTERYN_APPROXIMATION',
        'recipes': recipe['provenance'],
        'constructors': [{'item': KEY, 'quest': QUEST, 'recipe_title': recipe['display_name'],
                          'role': 'Torch', 'weight': weight}],
    }


def extend_references(records, root):
    torch, _ = constructor(root)
    prior = next((row for row in records if row['identity']['key'] == KEY), None)
    if prior is None:
        records.append(torch)
    elif prior != torch:
        raise ValueError('Magnolia torch definition changed')

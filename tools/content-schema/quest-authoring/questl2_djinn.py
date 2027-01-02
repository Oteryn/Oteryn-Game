"""Djinn faction mission data; reuse the existing exchange and world-reward owners."""
import hashlib
import json
from pathlib import Path
import re

NPCS = ('baa_leal', 'partos', 'alesar', 'yaman', 'bo_ques', 'rata_mari',
        'fa_hradin', 'gabel', 'malor', 'the_orc_king', 'haroun', 'nah_bob')
ITEMS = {3029, 3035, 3231, 3232, 3233, 3234, 3243, 3607}
ROOT = 'oteryn:quest-progress/quest/u7_4/djinn_war/'


def append(add, state, callbacks, offers, inputs, pin):
    def path(npc):
        return f'data-global/npc/{npc}.lua'

    def text(npc, needle):
        rows = inputs[path(npc)].decode().splitlines()
        for number, line in enumerate(rows, 1):
            for value in re.findall(r'"([^"\n]*)"', line):
                if needle in value:
                    return value, f'crystal:{pin}:{path(npc)}:{number}:sha256:{hashlib.sha256(inputs[path(npc)]).hexdigest()}'
        raise ValueError('Djinn source speech changed: ' + npc + ':' + needle)

    def marid_reply(npc, needle):
        # Keep the whole speech. The matching line alone can omit the next contact.
        raw = inputs[path(npc)]
        rows = raw.decode().splitlines()
        for index, line in enumerate(rows):
            if needle not in line or not line.strip().startswith('"'):
                continue
            first = last = index
            while first and rows[first - 1].strip().startswith('"'):
                first -= 1
            while last + 1 < len(rows) and rows[last + 1].strip().startswith('"'):
                last += 1
            reply = [json.loads(row.strip().removesuffix(',')) for row in rows[first:last + 1]]
            source = f'crystal:{pin}:{path(npc)}:{first + 1}-{last + 1}:sha256:{hashlib.sha256(raw).hexdigest()}'
            return reply, source
        raise ValueError('Missing Marid speech: ' + npc + ':' + needle)

    def speech(faction, npc, needle):
        line, witness = text(npc, needle)
        if faction == 'efreet':
            # Preserve the entire say block: subsequent lines give destinations
            # and the next contact. Fandom corrects Malor's report question.
            if npc == 'malor' and needle == 'Have you found':
                return [line.replace("Malor's personal", "Gabel's personal")], witness
            raw = inputs[path(npc)].decode()
            for block in re.finditer(r'npcHandler:say\(\{(.*?)\}, npc, creature\)', raw, re.S):
                lines = re.findall(r'"([^"\n]*)"', block[1])
                if line in lines:
                    first = raw.count('\n', 0, block.start()) + 1
                    last = first + block[0].count('\n')
                    return lines, re.sub(r':\d+:sha256:', f':{first}-{last}:sha256:', witness)
        return [line], witness

    def s(faction, suffix, before, after=None):
        return state(ROOT + faction + '_faction/' + suffix, before,
                     before if after is None else after, preserve=after is None)

    def requirement(faction, suffix, value):
        return {'track': ROOT + faction + '_faction/' + suffix,
                'minimum': value, 'maximum': value}

    def grant(key, faction, npc, words, states, needle, topic=0, requires=(), **values):
        if faction == 'marid' and key not in ('lamp-issue', 'spy-report-issue'):
            replies, witness = marid_reply(npc, needle)
        else:
            replies, witness = speech(faction, npc, needle)
        add('l2-' + faction + '-' + key, 'the_djinn_war_' + faction + '_faction',
            npc, words, states, topic=topic, requires=requires, **values)
        callbacks[-1].update(reply=replies, sources=[witness])
        if faction == 'efreet':
            callbacks[-1]['sources'].append(
                'tibiawiki-fandom:The Djinn War - Efreet Faction/Spoiler:2023-04-26')

    def offer(faction, npc, words, topic, states, needle, requires=(), before=0):
        reply, _ = speech(faction, npc, needle)
        offers.append({'npc': 'oteryn:npc.' + npc, 'keywords': words,
                       'topic': before, 'next_topic': topic, 'storage': states,
                       'requires': list(requires), 'reply': reply})

    # The two start flags are checked atomically by the existing fenced writer.
    for faction, npc, needle in [('efreet', 'baa_leal', 'Are you interested, human?'),
                                 ('marid', 'bo_ques', 'Are you interested?')]:
        other = 'marid' if faction == 'efreet' else 'efreet'
        exclusive = [requirement(other, 'start', 0)]
        exclusive += [
            {'track': ROOT + f'faction/{faction}_door', 'minimum': 1, 'maximum': 1},
            {'track': ROOT + f'faction/{other}_door', 'minimum': 0, 'maximum': 0},
        ]
        pending = [s(faction, 'start', 0), s(faction, 'mission01', 0)]
        offer(faction, npc, ['mission'], 1, pending, needle, exclusive)
        grant('enlist', faction, npc, ['yes'],
              [s(faction, 'start', 0, 1), s(faction, 'mission01', 0, 1)],
              'Listen! Since our base' if faction == 'efreet' else 'Fine! Even though',
              topic=1, requires=exclusive)

    grant('supplies', 'efreet', 'partos', ['supplies'], [s('efreet', 'mission01', 1, 2)],
          "I won't tell you anything!", requires=[requirement('efreet', 'start', 1)])
    offer('efreet', 'baa_leal', ['mission'], 2, [s('efreet', 'mission01', 2)], 'Did you find the thief')
    offer('efreet', 'baa_leal', ['yes'], 3, [s('efreet', 'mission01', 2)], 'What is his name', before=2)
    grant('thief-report', 'efreet', 'baa_leal', ['partos'], [s('efreet', 'mission01', 2, 3)],
          'You found the thief!', topic=3, give=(3035, 6))
    offer('efreet', 'alesar', ['mission'], 1, [s('efreet', 'mission02', 0)],
          'Are you prepared to embark', [requirement('efreet', 'mission01', 3)])
    grant('tear-mission', 'efreet', 'alesar', ['yes'],
          [s('efreet', 'mission02', 0, 1), s('efreet', 'door_to_marid_territory', 0, 1)],
          "All right then, human.", topic=1, requires=[requirement('efreet', 'mission01', 3)])
    offer('efreet', 'alesar', ['mission'], 2, [s('efreet', 'mission02', 2)], 'Did you find the tear')
    grant('tear-return', 'efreet', 'alesar', ['yes'], [s('efreet', 'mission02', 2, 3)],
          'You have really managed to steal', topic=2, take=[(3233, 1)])

    offer('marid', 'bo_ques', ['cookbook'], 2, [s('marid', 'mission01', 1)],
          'Can I have it?')
    grant('cookbook', 'marid', 'bo_ques', ['yes'], [s('marid', 'mission01', 1, 2)],
          'The book! You have it!', topic=2, take=[(3234, 1)], give=(3029, 3))
    grant('spy-mission', 'marid', 'fa_hradin', ['mission', 'spy report'],
          [s('marid', 'mission02', 0, 1), s('marid', 'door_to_efreet_territory', 0, 1)],
          'The password is {PIEDPIPER}', requires=[requirement('marid', 'mission01', 2)])
    grant('cheese-request', 'marid', 'rata_mari', ['spyreport', 'mission', 'spy report'],
          [s('marid', 'rata_mari', 0, 1)], 'I need some cheese!',
          requires=[requirement('marid', 'mission02', 1)])
    offer('marid', 'rata_mari', ['spyreport', 'mission', 'spy report'], 1, [s('marid', 'rata_mari', 1)],
          'have you brought me the cheese', [requirement('marid', 'mission02', 1)])
    grant('spy-report-issue', 'marid', 'rata_mari', ['yes'], [s('marid', 'rata_mari', 1, 2)],
          'Here is the spyreport', topic=1, take=[(3607, 1)], give=(3232, 1),
          requires=[requirement('marid', 'mission02', 1)])
    offer('marid', 'fa_hradin', ['mission', 'spy report'], 1, [s('marid', 'mission02', 1)],
          'Did you already retrieve the spyreport?')
    grant('spy-report', 'marid', 'fa_hradin', ['yes'], [s('marid', 'mission02', 1, 2)],
          'You have the report?', topic=1, take=[(3232, 1)],
          requires=[requirement('marid', 'rata_mari', 2)])

    for faction, npc, prior, enemy_door in [
            ('efreet', 'malor', 3, 'door_to_marid_territory'),
            ('marid', 'gabel', 2, 'door_to_efreet_territory')]:
        offer(faction, npc, ['mission'], 1, [s(faction, 'mission03', 0)],
              'Are you prepared to', [requirement(faction, 'mission02', prior)])
        offers[-1].update(msg_contains=True, any_topic=True)
        grant('lamp-mission', faction, npc, ['yes'], [s(faction, 'mission03', 0, 1)],
              'Once you have' if faction == 'efreet' else 'Once you have acquired', topic=1,
              requires=[requirement(faction, 'mission02', prior)])
        callbacks[-1].update(msg_contains=True, exclude_keywords=["mission"])
        # The source has one global ReceivedLamp flag; exclusive faction starts
        # make the active faction's exact DoorToLamp flag an equivalent once key.
        lamp_topic = 31 if faction == 'efreet' else 32
        offer(faction, 'the_orc_king', ['lamp'], lamp_topic, [s(faction, 'door_to_lamp', 0)],
              'Who do you want to trap', [requirement(faction, 'mission03', 1)])
        grant('lamp-issue', faction, 'the_orc_king', ['malor'],
              [s(faction, 'door_to_lamp', 0, 1)], 'Take the lamp', topic=lamp_topic,
              requires=[requirement(faction, 'mission03', 1)], give=(3231, 1))
        offer(faction, npc, ['mission'], 2, [s(faction, 'mission03', 2)], 'Have you found')
        offers[-1].update(msg_contains=True, any_topic=True)
        grant('finish', faction, npc, ['yes'],
              [s(faction, 'mission03', 2, 3), s(faction, enemy_door, 1)],
              'permission to trade' if faction == 'efreet' else 'welcome to trade', topic=2,
              requires=[requirement(faction, 'start', 1)],
              achievement=f'oteryn:achievement/{faction}_ally')
        callbacks[-1].update(msg_contains=True, exclude_keywords=["mission"])
        _, achievement_witness = text(npc, faction.capitalize() + ' Ally')
        callbacks[-1]['sources'].append(achievement_witness)
        if faction == 'efreet':
            callbacks[-1].update(completes=True)


def world_callbacks(inputs, pin):
    path = 'data-global/scripts/actions/other/others/quest_system2.lua'
    fountain = 'data-global/scripts/quests/the_djinn_war_quest/action_water_fountain.lua'
    rows = []
    for faction, unique in [('efreet', 2285), ('marid', 3024)]:
        track = ROOT + faction + '_faction/mission03'
        rows.append({
            'key': 'oteryn:quest-callback/l2-djinn-' + faction + '-lamp',
            'quest': 'oteryn:quest.the_djinn_war_' + faction + '_faction',
            'trigger': 'use',
            'selector': {'position': None, 'unique': unique, 'action': None, 'appearance': None},
            'lever': None, 'reversible': False, 'passages': [], 'teleport': None,
            'storage': [{'track': track, 'minimum': 1, 'maximum': 1, 'set': 2}],
            'offerings': [], 'item_on_target': {
                'item': 'oteryn:item.tibia.i3231', 'count': 1,
                'replacement': 'oteryn:item.tibia.i3243',
                'target_replacement': None},
            'return_on_failure': False, 'failure_message': None,
            'effects': {},
            'sources': [f'crystalserver:{pin}:{path}:2-484:sha256:{hashlib.sha256(inputs[path]).hexdigest()}'],
        })
        if faction == 'marid':
            root = Path(__file__).resolve().parents[3]
            bindings = json.loads((root / 'tools/content-schema/world-authoring/samples/'
                                   'quest-chest-bindings/classic-quests.json').read_bytes())
            lamp = bindings['marid_lamp']
            if lamp['unique'] != unique:
                raise ValueError('Marid lamp UID changed')
            x, y, z = lamp['position']
            cues = json.loads((root / 'content/presentations/bindings/client-ids.json').read_bytes())
            red = next(c['client_id'] for c in cues['records']
                       if c.get('source_member') == 'CONST_ME_MAGIC_RED')
            rows[-1]['effects']['magic'] = {'position': {'x': x, 'y': y, 'floor': -z}, 'effect': red}
            rows[-1]['sources'].append(
                f"crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/startup/tables/item.lua:"
                f"{lamp['source_line']}-4218:sha256:{bindings['lamp_source_sha256']}")
        if faction == 'efreet':
            startup = Path(__file__).resolve().parents[1] / 'world-authoring/samples/classic-quest-startup.json'
            [lamp] = [b for b in json.loads(startup.read_bytes())['bindings']
                      if b['attribute'] == 'unique' and b['value'] == unique]
            x, y, z = lamp['position']
            # quest_system2.lua sends CONST_ME_MAGIC_BLUE at the exchanged lamp.
            rows[-1]['effects']['magic'] = {'position': {'x': x, 'y': y, 'floor': -z}, 'effect': 13}
            rows[-1]['sources'].append(lamp['source'])
    rows.append({
        'key': 'oteryn:quest-callback/l2-djinn-tear-fountain',
        'quest': 'oteryn:quest.the_djinn_war_efreet_faction', 'trigger': 'use',
        'selector': {'position': None, 'unique': None, 'action': 12105, 'appearance': None},
        'lever': None, 'reversible': False, 'passages': [], 'teleport': None,
        'storage': [{'track': ROOT + 'efreet_faction/mission02',
                     'minimum': 1, 'maximum': 1, 'set': 2}],
        'offerings': [], 'item_on_target': None, 'return_on_failure': False,
        'failure_message': None,
        'effects': {'item_reward': {'item': 'oteryn:item.tibia.i3233',
                    'count': 1, 'contents': []}},
        'sources': [f'crystalserver:{pin}:{fountain}:3-13:sha256:{hashlib.sha256(inputs[fountain]).hexdigest()}'],
    })
    return {'schema': 1, 'callbacks': rows}


def shops(inputs, pin):
    profiles = json.loads((Path(__file__).resolve().parents[3] /
                          'content/items/definitions/spell-native-profiles.json').read_bytes())
    charges = {r['production_definition']['production_key']:
               r['semantics'].get('charges', {}).get('value', {}).get('count', {}).get('value')
               for r in profiles['records']
               if r['semantics'].get('charges', {}).get('state') == 'KNOWN'
               and r['semantics']['charges']['value'].get('count', {}).get('state') == 'KNOWN'
               and type(r['semantics']['charges']['value']['count'].get('value')) is int}
    result = []
    for faction, npcs in [('efreet', ('alesar', 'yaman')), ('marid', ('haroun', 'nah_bob'))]:
        for npc in npcs:
            path = f'data-global/npc/{npc}.lua'
            raw = inputs[path].decode()
            match = re.search(r'npcConfig\.shop\s*=\s*\{(.*?)\n\}', raw, re.S)
            if match is None:
                raise ValueError('Djinn shop source missing: ' + npc)
            offers = []
            for row in re.findall(r'\{([^{}]*clientId\s*=\s*\d+[^{}]*)\}', match.group(1)):
                fields = {k: int(v) for k, v in re.findall(r'(\w+)\s*=\s*(\d+)', row)}
                for field in ('count', 'subType'):
                    if re.search(r'\b' + field + r'\s*=', row) and field not in fields:
                        raise ValueError('Unresolved Djinn source scalar: ' + npc + ':' + field)
                if 'count' in fields:
                    expected = charges.get(f"oteryn:item.tibia.i{fields['clientId']}")
                    if expected != fields['count'] or fields.get('subType', expected) != expected:
                        raise ValueError('Djinn full-charge source mismatch: ' + npc + ':' + row)
                subtype = fields.get('subType', fields.get('count'))
                if npc == 'alesar' and fields['clientId'] == 3284 and subtype is None:
                    # Crystal data/items/items.xml:8551 gives the ice rapier one default charge.
                    subtype = charges['oteryn:item.tibia.i3284']
                for verb, direction in [('buy', 'SellToPlayer'), ('sell', 'BuyFromPlayer')]:
                    if verb not in fields:
                        continue
                    offers.append({
                        'item': {'family': 'Item', 'key': f"oteryn:item.tibia.i{fields['clientId']}",
                                 'revision': 'definition-r1'},
                        'direction': direction, 'unit_price': fields[verb],
                        'count': 1, 'sub_type': subtype,
                        'requirements': [{
                            'quest': 'oteryn:quest.the_djinn_war_' + faction + '_faction',
                            'track': ROOT + faction + '_faction/mission03',
                            'initial': 0, 'minimum': 3, 'maximum': 3}],
                    })
            if not offers:
                raise ValueError('Empty Djinn source menu: ' + npc)
            first_line = raw[:match.start()].count('\n') + 1
            result.append({'npc': 'oteryn:npc.' + npc,
                           'service': 'oteryn:service.quest.djinn.' + npc,
                           'offers': offers,
                           'sources': [f'crystal:{pin}:{path}:{first_line}:sha256:{hashlib.sha256(inputs[path]).hexdigest()}']})
    return result

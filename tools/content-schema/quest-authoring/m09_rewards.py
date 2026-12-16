"""Source-bounded Rookie Guard multi-output grant; no journey completion claim.

Vascalir's mission 11 acceptance, Crystal 9f5a72c, grants both Items after the
second yes. The separate map mark remains outside this item participant.
"""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
TRACK = 'oteryn:quest-progress/quest/u9_1/the_rookie_guard/'
SOURCE = ('https://raw.githubusercontent.com/zimbadev/crystalserver/'
          '9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d/data-global/npc/vascalir.lua')


def outputs():
    storage = [
        {'track': TRACK+'mission10', 'minimum': 3, 'maximum': 3, 'set': 3, 'preserve': True},
        {'track': TRACK+'mission11', 'minimum': -1, 'maximum': -1, 'set': 1},
    ]
    callback = {
        'key': 'oteryn:quest-reward/m09-rookie-mission11',
        'quest': 'oteryn:quest.the_rookie_guard_quest', 'npc': 'oteryn:npc.vascalir',
        'topic': 91, 'next_topic': 0, 'keywords': ['yes'], 'storage': storage, 'take': [],
        'give': {'item': 'oteryn:item.tibia.i3054', 'count': 1, 'contents': [],
                  'additional': [{'item': 'oteryn:item.tibia.i12785', 'count': 1}]},
        'outfit': None, 'achievement': None,
        'reply': [('Alright. Here is the empty flask to use on a dead wasp. '
               'Be careful and wear your silver amulet for poison protection!')],
        'sources': [SOURCE, 'docs/reference/content-prep/qmech-m09/reward-sources.md']}
    offer = {'npc': 'oteryn:npc.vascalir', 'keywords': ['yes'], 'topic': 0,
                 'next_topic': 91, 'storage': [dict(s, preserve=True, set=0) for s in storage],
                 'reply': [('I can give you a silver amulet and a flask to collect wasp '
                        'poison. Are you prepared for that mission?')]}
    # Mission 2 opening, Crystal 201189f8 data-global/npc/vascalir.lua:189-199:
    # "yes" (alias "mission") while Mission02 is -1 asks the question that the
    # q115-rookie-guard topic 2 confirmation answers. The greeting at :63-66
    # refuses a new questline above level 5; a started questline has no cap.
    # |PLAYERNAME| is dropped because offer replies do not substitute it.
    opening = {
        'npc': 'oteryn:npc.vascalir', 'keywords': ['yes', 'mission'], 'topic': 0,
        'next_topic': 2,
        'reply': [("Have you ever heard of Kraknaknork? He's a powerful orc shaman who has "
                   'recently risen from the orc tribe and started to terrorise Rookgaard. '
                   'Maybe we can kill several birds with one stone. Listen: ...'),
                  ('What would you say about you defeat Kraknaknork, save Rookgaard and earn '
                   'some experience and better equipment on the way? Sounds good?')]}
    mission02 = {'track': TRACK+'mission02', 'minimum': -1, 'maximum': -1, 'set': 1,
                 'preserve': True}
    openings = [
        {**opening, 'storage': [mission02, {'track': TRACK+'questline', 'minimum': -1,
                                            'maximum': -1, 'set': 1, 'preserve': True}],
         'minimum_level': 1, 'maximum_level': 5,
         'failure_reply': [('Thank you for offering your help - but you are already too '
                            'experienced to start this quest. Just go on hunting monsters, '
                            "you'll be better off that way.")]},
        {**opening, 'storage': [mission02, {'track': TRACK+'questline', 'minimum': 0,
                                            'maximum': 1, 'set': 1, 'preserve': True}]},
    ]
    recovery = [
        ('lily', 'no', 0, 41, 'mission04', 2, 12671,
         "Is something... wrong? You didn't lose the herbs, did you?"),
        ('lily', 'yes', 41, 42, 'mission04', 2, 12671,
         "Well, at least you're honest. I can give you another sack, but only if you promise not to lose them this time. Okay?"),
        ('vascalir', 'yes', 0, 43, 'mission11', 3, 12784,
         "Oh, but you don't carry any - did you lose the flask? I can give you a new empty one, but that will also reset your mission, meaning you have to extract new poison. Would you like that?"),
    ]
    recovery_offers = [
        {'npc': f'oteryn:npc.{speaker}', 'keywords': [word], 'topic': before,
         'next_topic': after, 'storage': [
             {'track': TRACK+track, 'minimum': stage, 'maximum': stage,
              'set': stage, 'preserve': True}],
         'inventory': [{'item': f'oteryn:item.tibia.i{item}', 'minimum': 0, 'maximum': 0}],
         'reply': [reply]}
        for speaker, word, before, after, track, stage, item, reply in recovery
    ]
    chests = []
    for label, x, y, item, count in [
            ('telescope', 32144, 32968, 9616, 1),
            ('ingots', 32139, 32978, 9058, 3)]:
        # Both cells and their appearance are measured from the admitted map.
        # The item-to-cell allocation is explicitly an Oteryn choice; see notes.
        chests.append({
            'key': 'oteryn:quest-callback/m09-treasure-'+label,
            'quest': 'oteryn:quest.treasure_hunt_quest', 'trigger': 'use',
            'selector': {'position': {'x': x, 'y': y, 'floor': -13},
                          'unique': None, 'action': None, 'appearance': 2478},
            'lever': None, 'reversible': False, 'passages': [], 'teleport': None,
            'storage': [{'track': 'oteryn:quest-progress/m09/treasure/'+label,
                          'minimum': -1, 'maximum': 0,
                          'set': 2 if label == 'telescope' else 1}],
            'offerings': [], 'item_on_target': None, 'return_on_failure': False,
            'failure_message': None, 'success_message': 'You found the hidden treasure.',
            'sources': ['https://www.tibiawiki.com.br/index.php?title=Treasure_Hunt_Quest&oldid=431833#Recompensa',
                     'docs/reference/content-prep/qmech-m09/reward-sources.md'],
            'effects': {'item_reward': {'item': f'oteryn:item.tibia.i{item}',
                                          'count': count, 'contents': []}},
            # Lane qc: the treasure-room telescope chest closes the quest log.
            **({'completes': True} if label == 'telescope' else {})})
    # A character who received the telescope under the original claim can
    # record completion at the same chest without minting a second telescope.
    telescope = chests[0]
    recovery = {
        **telescope,
        'key': 'oteryn:quest-callback/m09-treasure-telescope-legacy',
        'storage': [{**telescope['storage'][0], 'minimum': 1, 'maximum': 1}],
        'effects': {},
    }
    chests.append(recovery)
    return {
        'content/quests/npc-callbacks/m09-rookie.json':
            {'schema': 1, 'callbacks': [callback]},
        'content/quests/npc-offers/m09-rookie.json': {'schema': 1, 'offers': [offer, *openings, *recovery_offers]},
        'content/quests/world-callbacks/m09-treasure.json':
            {'schema': 1, 'callbacks': chests},
        'content/dialogues/quests/m09-rookie-greetings.json': {'schema': 1, 'npcs': [{
            'npc': 'oteryn:npc.vascalir', 'greet': 'Greetings, |PLAYERNAME|.',
            'farewell': 'Good bye, |PLAYERNAME|.', 'walkaway': 'Good bye.',
            'sources': [f'crystal:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:'
                     f'data/npclib/npc_system/npc_handler.lua:{line}:sha256:'
                     '8479e2aa7904915ef23bcbc50eef3ac9c9a8b2588cc16dc8713f33fa0cfec35a'
                     for line in (81, 82, 83)]}]},
    }


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    for path, value in outputs().items():
        expected = json.dumps(value, indent=2)+'\n'
        if args.check:
            if (ROOT/path).read_text() != expected:
                raise SystemExit('M09 generated reward differs: '+path)
        else:
            (ROOT/path).write_text(expected)

"""Bind selected Oteryn TALK starters; phrases are authored route choices.

These are the selected recipes' briefings, not claims of original Lua dialogue
parity or completed quests. Later stages retain their separate native owners.
"""
import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = 'content/quests/authored-bindings/m01a-starter-talk-routes.json'
ROUTES = [
    ('goblin_merchant_quest', 'rafzan', 'six jobs'),
    ('machinery_of_war_quest', 'baxter', 'orc-war commission'),
    ('authored.annual_autumn_vintage', 'emilie', 'cellar assignment'),
    ('barbarian_test', 'sven', 'barbarian test'),
]

SPAN = "content/quests/definitions/quests-00200-00299.json"
QUEST = "oteryn:quest.authored.annual_autumn_vintage"
PROGRESS = "oteryn:quest-progress/authored/annual_autumn_vintage/"
WIKI = "https://tibia.fandom.com/index.php?curid=50858&oldid=1079774"
BR_WIKI = "https://www.tibiawiki.com.br/index.php?title=Annual_Autumn_Vintage&oldid=443757"
SOURCE_REGION = "content/world/placements/region-z08-x127-y123.b3"
SOURCES = [
    "oteryn-authored:chosen-recipe:annual-autumn-vintage:quest-r1",
    "canonical:" + SPAN + ":sha256:" + hashlib.sha256((ROOT / SPAN).read_bytes()).hexdigest(),
    WIKI, BR_WIKI, SOURCE_REGION,
]
BERRIES = "oteryn:item.tibia.i12252"
SUGAR = "oteryn:item.tibia.i12275"
SUGAR_WIKI = "https://tibia.fandom.com/wiki/Sugar"
SUGAR_PLANTS = [(32596, 31569, 12269), (32597, 31569, 12268), (32596, 31570, 12267), (32597, 31570, 12266)]
POTIONS = ["oteryn:item.tibia.i266", "oteryn:item.tibia.i268"]

def track(suffix, initial, maximum):
    return {"key": PROGRESS + suffix, "initial": initial,
            "minimum": initial, "maximum": maximum}

def gate(suffix, minimum, maximum, target, preserve=False):
    row = {"track": PROGRESS + suffix, "minimum": minimum, "maximum": maximum, "set": target}
    if preserve:
        row["preserve"] = True
    return row

def position(x, y):
    return {"x": x, "y": y, "floor": -8}

def site(key, trigger, x, y, appearance, ordinal, storage):
    pos = position(x, y)
    return {
        "key": "oteryn:quest-callback/authored-annual-vintage/" + key,
        "quest": QUEST, "trigger": trigger,
        "selector": {"position": pos, "appearance": appearance, "unique": None, "action": None,
                     "native": {"position": pos, "ordinal": ordinal, "appearance": appearance}},
        "lever": None, "reversible": False, "passages": [], "teleport": None,
        "requires_world_admission": True, "storage": storage, "offerings": [],
        "return_on_failure": False, "sources": SOURCES,
    }

def complete_stage(key, trigger, callback, completes=False):
    return {"key": key, "completes": completes,
            "trigger": {"kind": trigger, "callback": callback}}

def extend_annual_vintage(quest):
    assert quest["quest"] == QUEST
    quest["tracks"] += [
        track("collected", 0, 10), track("batch", 0, 12),
        track("settled-at", 0, 9_223_372_036_854_775_807),
    ]
    for index, (x, y, appearance) in enumerate(SUGAR_PLANTS, 1):
        sugar = site(f"sugar-{index}", "use", x, y, appearance, 1, [dict(gate("s1", 1, 1, 1), preserve=False)])
        sugar["selector"] = {"native": sugar["selector"]["native"]}
        sugar["sources"] = [*SOURCES[:2], WIKI, SUGAR_WIKI, SOURCE_REGION]
        sugar["effects"] = {
            "item_reward": {"item": SUGAR, "count": 1, "contents": [], "additional": []},
            "item_reward_per_use": True,
        }
        quest["stages"].append(complete_stage(f"sugar-{index}", "map_use", sugar))
    for index, x in enumerate([32573, 32575, 32577], 1):
        mould = site(f"mould-{index}", "use", x, 31563, 7818, 1,
                     [gate("s1", 1, 1, 1, True)])
        mould["item_on_target"] = {
            "item": BERRIES, "count": 1, "selected_instance": True,
            "replacement": None, "target_replacement": None,
        }
        mould["state_ops"] = [{
            "track": PROGRESS + "batch",
            "from": {"kind": "between", "minimum": 0, "maximum": 9},
            "effect": {"kind": "add", "value": 1},
        }]
        mould["success_message"] = "Squish!"
        quest["stages"].append(complete_stage(f"s3-mould-{index}", "map_use", mould))
    for index, (x, y) in enumerate([(32574,31570),(32574,31571),(32576,31570)], 1):
        press = site(f"vat-{index}", "step_in", x, y, 12258, 0, [gate("batch", 10, 10, 11)])
        press["success_message"] = "The vintage is ready. Speak to Gruffy."
        quest["stages"].append(complete_stage(f"s4-vat-{index}", "step_in", press))
    reward = {
        "key": "oteryn:quest-reward/authored-annual-vintage/gruffy",
        "quest": QUEST, "npc": "oteryn:npc.gruffy", "keywords": ["vintage"],
        "topic": 0, "next_topic": 0,
        "storage": [gate("batch",11,11,12)],
        "state_ops": [{
            "track": PROGRESS + "settled-at",
            "from": {"kind":"elapsed_at_least","seconds":86_400},
            "effect":{"kind":"set_now"},
        }],
        "take": [], "give": {"item":POTIONS[0], "count":3,
                             "additional":[{"item":POTIONS[1],"count":3}]},
        "outfit": None, "achievement": None, "per_occurrence_mint": True,
        "completes": True, "reply": ["The vintage is complete. Here are your potions."],
        "sources": SOURCES,
    }
    quest["stages"].append(complete_stage("s5", "npc_dialogue", reward, True))
    repeat = {
        "key": "oteryn:quest-reward/authored-annual-vintage/gruffy-next-day",
        "quest": QUEST, "npc": "oteryn:npc.gruffy", "keywords": ["next vintage"],
        "topic": 0, "next_topic": 0,
        "storage": [gate("batch",12,12,0), gate("collected",0,10,0)],
        "state_ops": [{
            "track": PROGRESS + "settled-at",
            "from": {"kind":"elapsed_at_least","seconds":86_400},
            "effect":{"kind":"add","value":0},
        }],
        "take": [], "give": None, "outfit": None, "achievement": None,
        "reply": ["Gather ten bunches for today's vintage."],
        "sources": SOURCES,
    }
    quest["stages"].append(complete_stage("next-day", "npc_dialogue", repeat))



def build():
    index = json.loads((ROOT / 'content/quests/definitions/index.json').read_text())
    definitions = {row['definition']['identity']['key']: (path, row['definition'])
                   for path in index['shards']
                   for row in json.loads((ROOT / path).read_text())['records']}
    npc_index = json.loads((ROOT / 'content/npcs/definitions/index.json').read_text())
    npcs = {row['declaration']['identity']['key'] for path in npc_index['shards']
            for row in json.loads((ROOT / path).read_text())['records']}
    quests = []
    for slug, npc, keyword in ROUTES:
        key = 'oteryn:quest.' + slug
        assert 'oteryn:npc.' + npc in npcs, 'briefing NPC must exist in the real catalogue'
        path, definition = definitions[key]
        imported = definition.get('definition_profile') != 'oteryn_authored_v1'
        if imported:
            selected = definition['oteryn_recipe']
            assert selected['profile'] == 'chosen_source_completion_v1'
            assert selected['chosen_data_complete']
            assert selected['payload']['identity'] == definition['identity']
            recipe = selected['payload']['recipe']
        else:
            assert definition['data_complete']
            recipe = definition['recipe']
        stage = recipe['stages'][0]
        assert stage['key'] == 's1' and stage['kind'] == 'talk' and stage['count'] == 1
        assert npc.capitalize() in stage['targets']
        assert not recipe['requirements']['prerequisites']
        prefix = 'chosen-source/' if imported else 'authored/'
        local = slug.removeprefix('authored.')
        track = 'oteryn:quest-progress/' + prefix + local + '/s1'
        sources = [path + ': selected recipe s1',
                   'tools/content-schema/quest-authoring/m01a_talk_routes.py: authored briefing choices']
        callback = {'key': 'oteryn:quest-reward/native-talk/' + local + '/s1',
                    'quest': key, 'npc': 'oteryn:npc.' + npc,
                    'keywords': [keyword], 'topic': 0, 'next_topic': 0,
                    'storage': [{'track': track, 'minimum': 0, 'maximum': 0, 'set': 1}],
                    'take': [], 'give': None, 'outfit': None, 'achievement': None,
                    'reply': ['Next: ' + recipe['stages'][1]['objective']], 'sources': sources}
        if slug == 'machinery_of_war_quest':
            callback['keywords'].insert(0, 'orc war')
            sources.append('https://tibia.fandom.com/index.php?curid=25591&oldid=898558#First_Meeting')
        if recipe['requirements']['min_level']:
            callback['minimum_level'] = recipe['requirements']['min_level']
        if recipe['requirements']['premium']:
            callback['requires_premium'] = True
        quests.append({'quest': key,
                       'recipe_sha256': hashlib.sha256(json.dumps(recipe, sort_keys=True, separators=(',', ':'), ensure_ascii=False).encode()).hexdigest(),
                       'tracks': [{'key': track, 'initial': 0, 'minimum': 0, 'maximum': 1}],
                       'stages': [{'key': 's1', 'completes': False,
                                   'trigger': {'kind': 'npc_dialogue', 'callback': callback}}],
                       'sources': sources})
    for quest in quests:
        if quest['quest'] == QUEST:
            extend_annual_vintage(quest)
    return (json.dumps({'schema': 1, 'quests': quests}, indent=2, ensure_ascii=False) + '\n').encode()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    expected = build()
    path = ROOT / OUTPUT
    if args.check:
        if not path.is_file() or path.read_bytes() != expected:
            raise ValueError('stale M01a starter TALK bindings')
    else:
        path.write_bytes(expected)

if __name__ == '__main__':
    main()

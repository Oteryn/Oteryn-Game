#!/usr/bin/env python3
"""Census 15.30 bosses and stage source-checked boss profiles."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import hashlib
import json
import re
import sqlite3
import subprocess
import sys
from pathlib import Path
from urllib.parse import urlencode
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(ROOT / 'tools/content-schema/monster-authoring'))
import canary_batch
import wiki_br_capture as wiki
import boss_corpse_profiles as corpses
from creature_admission_stage import CANARY_REVISION as CANARY
from appearance_membership import load_admitted

CRYSTAL = corpses.PIN

EXCLUDED = frozenset({
    "Banner's Nemesis", 'The Greedking', 'Kusuma', 'The Moonlight Aster', 'The Winter Bloom',
})
OUTPUT = ROOT / 'imports/crystalserver/t5-boss-census.json'
QUEST_CORPSES = ROOT / 'imports/crystalserver/t5-boss-quest-corpses.json'


def read(path):
    return json.loads(path.read_bytes())


def records(pattern):
    for path in sorted(ROOT.glob(pattern)):
        yield from read(path)['records']


def key(name):
    return re.sub(r'[^a-z0-9]+', '_', name.casefold()).strip('_')


def request(**params):
    query = urlencode({'action': 'query', 'format': 'json', 'formatversion': '2', **params})
    req = Request(f'{wiki.API}?{query}', headers={'User-Agent': wiki.USER_AGENT})
    with urlopen(req, timeout=30) as response:
        data = json.load(response)
    if 'error' in data:
        raise ValueError(data['error'])
    return data


def capture_wiki(destination):
    """Record category membership and page revisions using the public BR API."""
    members = {}
    continuation = {}
    while True:
        result = request(list='categorymembers', cmtitle='Category:Bosses',
                         cmnamespace=0, cmlimit=500, **continuation)
        members.update((row['pageid'], row['title']) for row in result['query']['categorymembers'])
        continuation = result.get('continue')
        if continuation is None:
            break
    ids = sorted(members)
    pages = []
    # The API permits only one page with rvstart. Bulk-read current revisions
    # first, then obtain the historical revision only when needed.
    for start in range(0, len(ids), 25):
        result = request(pageids='|'.join(map(str, ids[start:start + 25])),
                         prop='revisions', rvprop='ids|timestamp|content', rvslots='main')
        for page in result['query']['pages']:
            title = page['title']
            if page.get('missing') or not page.get('revisions'):
                raise ValueError(f'category member lacks revision: {title}')
            revision = page['revisions'][0]
            text = revision['slots']['main']['content']
            if revision['timestamp'] >= wiki.CUT_TIMESTAMP:
                result = request(pageids=page['pageid'], prop='revisions',
                                 rvprop='ids|timestamp|content', rvslots='main',
                                 rvstart=wiki.CUT_TIMESTAMP, rvdir='older', rvlimit=1)
                historical = result['query']['pages'][0].get('revisions')
                if not historical:
                    pages.append({'title': title, 'page_id': page['pageid'], 'after_cut': True})
                    continue
                revision = historical[0]
                text = revision['slots']['main']['content']
            pages.append({'title': title, 'page_id': page['pageid'], 'revision_id': revision['revid'],
                          'timestamp': revision['timestamp'], 'text': text})
    if {page['page_id'] for page in pages} != set(members):
        raise ValueError('incomplete BR category capture')
    destination.write_text(json.dumps({'api': wiki.API, 'cut': wiki.CUT_TIMESTAMP, 'pages': pages},
                                      ensure_ascii=False) + '\n', encoding='utf-8')


def base_inventory():
    definitions = {}
    for row in records('content/creatures/definitions/creatures-*.json'):
        identity = row['definition']['identity']['key']
        details = row.get('authoring', {}).get('profile', {}).get('details', {})
        definitions[identity.rsplit('.', 1)[1]] = (identity, details)
    loot = {row['definition']['identity']['key'].rsplit('.', 1)[1]
            for row in records('content/loot/loot-0*.json')}
    spawns = {point['creature'].rsplit('.', 1)[1]
              for row in records('content/world/spawns/spawns-*.json')
              for point in row['declaration']['points']}
    encounters = {ref['key'].rsplit('.', 1)[1]
                  for row in records('content/encounters/definitions/encounters-*.json')
                  for ref in row['authoring']['profile']['details'].get('covers', [])}
    raids = {key(name) for row in records('content/encounters/raids/catalogue.json')
             if row.get('active') for name in row.get('boss_names', [])}
    levers = {row['creature_key'].rsplit('.', 1)[1]
              for row in records('content/encounters/bosses/crystal-lever-candidates.json')
              if row['creature_key']}
    return definitions, loot, spawns, encounters, raids, levers


def donor_index(root, revision, directories):
    """Read the tracked monster files from the pinned tree, without executing Lua."""
    def git(*args):
        return subprocess.check_output(['git', '-C', str(root), *args])

    if git('rev-parse', 'HEAD').decode().strip() != revision:
        raise ValueError(f'donor checkout must be at {revision}')
    if git('status', '--porcelain', '--untracked-files=no', '--', *directories):
        raise ValueError(f'donor source tree differs from {revision}')
    files = git('ls-tree', '-r', '--name-only', '-z', revision, '--', *directories)
    result = defaultdict(list)
    for path in files.decode().split('\0'):
        if not path.endswith('.lua'):
            continue
        raw = (root / path).read_bytes()
        match = re.search(rb"""Game\.createMonsterType\(\s*["'](.+?)["']\s*\)""", raw)
        if match:
            result[key(match[1].decode())].append((path, raw.decode(), {
                'path': path, 'line': raw.count(b'\n', 0, match.start()) + 1,
                'sha256': hashlib.sha256(raw).hexdigest(),
            }))
    return result


def named_spells(source):
    """Literal names in the standard attacks/defenses tables, with source lines."""
    inline = {'melee', 'combat', 'condition', 'speed', 'outfit', 'invisible', 'drunk',
              'strength', 'effect', *canary_batch.FIELD_ITEMS}
    for table in re.finditer(r'^\s*monster\.(?:attacks|defenses)\s*=\s*\{(.*?)^\}', source,
                             re.MULTILINE | re.DOTALL):
        for match in re.finditer(r"""\bname\s*=\s*["'](.+?)["']""", table[1]):
            name = match[1].casefold()
            if name not in inline:
                yield name, source.count('\n', 0, table.start(1) + match.start()) + 1


def wiki_ref(page, text):
    return {field: page[field] for field in ('title', 'page_id', 'revision_id', 'timestamp')} | {
        'sha256': hashlib.sha256(text.encode()).hexdigest(),
    }


def build(wiki_cache, archive, crystal, canary):
    cache = read(wiki_cache)
    if (cache['api'], cache['cut']) != (wiki.API, wiki.CUT_TIMESTAMP):
        raise ValueError('unexpected BR source or cutoff')
    definitions, loot, spawns, encounters, raids, levers = base_inventory()
    staticdata = {key(row['name']): row
                  for row in records('imports/cipsoft-staticdata/bosses/bosses-*.json')}
    abilities = {row['definition']['identity']['key']
                 for row in records('content/abilities/definitions/abilities-*.json')}
    donors = {
        'Crystal': donor_index(crystal, CRYSTAL, ('data-global/monster', 'data-crystal/monster')),
        'Canary': donor_index(canary, CANARY, ('data-otservbr-global/monster',)),
    }
    by_key = {key(page['title']): page for page in cache['pages']}
    if len(by_key) != len(cache['pages']):
        raise ValueError('non-unique BR boss keys')
    audit = []
    excluded = {key(name) for name in EXCLUDED}
    with sqlite3.connect(archive.resolve().as_uri() + '?mode=ro', uri=True) as en:
        english = {key(title): (page_id, title, revised, text)
                   for page_id, title, revised, text in en.execute(
                       'SELECT page_id, title, revised, wikitext FROM pages WHERE namespace = 0'
                   ) if key(title) in by_key or key(title) in staticdata}
        for slug in sorted(by_key.keys() | staticdata.keys()):
            page = by_key.get(slug)
            official = staticdata.get(slug)
            name = page['title'] if page else official['name']
            row = {'name': name}
            if official:
                row['staticdata'] = {field: official[field] for field in (
                    'source_id', 'source_index', 'staticdata_sha256')}
            br = page and not page.get('after_cut')
            en_row = english.get(slug)
            if br:
                text = page['text']
                _, fields = wiki.infobox(text)
                row['br'] = wiki_ref(page, text)
                for field in ('implemented', 'removed', 'isboss'):
                    if field in fields:
                        row['br'][field] = fields[field]
            if en_row:
                page_id, title, timestamp, text = en_row
                row['en'] = {
                    'title': title, 'page_id': page_id, 'timestamp': timestamp,
                    'sha256': hashlib.sha256(text.encode()).hexdigest(),
                }
            if slug in excluded:
                row['status'] = 'excluded_15_40'
                audit.append(row)
                continue
            if br and fields.get('isboss') == 'não':
                row['status'] = 'boss_classification_conflict' if official else 'category_non_boss'
                audit.append(row)
                continue
            if not br and not official:
                row['status'] = 'outside_cut'
                audit.append(row)
                continue
            definition = definitions.get(slug)
            if definition:
                identity, details = definition
                row['base'] = {
                    'creature': identity, 'spawn': slug in spawns, 'encounter': slug in encounters,
                    'lever_candidate': slug in levers, 'loot': slug in loot,
                    'active_raid': slug in raids,
                    'reward_boss_flag': details.get('system_eligibility', {}).get('reward_boss'),
                }
                if 'corpse_item' in details:
                    row['base']['corpse_item'] = details['corpse_item']['key']
            row['status'] = ('missing_definition' if not definition else
                             'definition_with_spawn_or_declarative_encounter' if slug in spawns or slug in encounters
                             else 'definition_without_spawn_or_declarative_encounter')
            if row['status'] == 'definition_without_spawn_or_declarative_encounter':
                row['disposition'] = ('corpse_profile_staged' if slug == 'the_keeper' else
                                      'active_raid_already_present' if slug in raids else
                                      'encounter_or_reward_closure_unverified')
            if row['status'] != 'definition_with_spawn_or_declarative_encounter':
                for donor, index in donors.items():
                    candidates = index.get(slug, [])
                    if not candidates:
                        continue
                    row[donor] = [ref for _, _, ref in candidates]
                    for _, source, ref in candidates:
                        spells = [{'name': name, 'line': line} for name, line in named_spells(source)
                                  if f'oteryn:ability.spell.{key(name)}' not in abilities]
                        if spells:
                            ref['named_spells_without_ability'] = spells
                if not definition:
                    if 'Crystal' not in row and 'Canary' not in row:
                        row['admission_blocker'] = 'no exact donor monster found'
                    elif any('named_spells_without_ability' in ref
                             for donor in donors for ref in row.get(donor, [])):
                        row['admission_blocker'] = 'named spell closure unproven'
                    else:
                        row['admission_blocker'] = 'complete creature source and dependency closure unproven'
            audit.append(row)
    return {
        'client_version': '15.30', 'br_api': wiki.API, 'br_cut': wiki.CUT_TIMESTAMP,
        'en_archive': 'tibia.fandom.com', 'staticdata': 'imports/cipsoft-staticdata/bosses',
        'donors': {'Crystal': {'repository': 'zimbadev/crystalserver', 'revision': CRYSTAL},
                   'Canary': {'repository': 'opentibiabr/canary', 'revision': CANARY}},
        'counts': dict(Counter(row['status'] for row in audit)),
        'rows_with_unmatched_named_donor_spells': sum(
            any('named_spells_without_ability' in ref
                for donor in donors for ref in row.get(donor, [])) for row in audit
        ),
        'active_raid_without_spawn_or_declarative_encounter': sum(
            row['status'] == 'definition_without_spawn_or_declarative_encounter'
            and row['base']['active_raid'] for row in audit
        ),
        'bosses': audit,
    }


def keeper_corpse(crystal, archive, wiki_cache, census):
    keeper, = [row for row in census['bosses'] if row['name'] == 'The Keeper']
    if keeper['base'].get('corpse_item') != 'oteryn:item.tibia.i11360':
        raise ValueError('The Keeper canonical corpse changed')
    corpse_id = int(keeper['base']['corpse_item'].rsplit('.i', 1)[1])
    bindings = corpses.binding_index((ROOT / 'imports/crystalserver/bindings/items.json').read_bytes())
    binding = bindings[str(corpse_id)]
    if binding['target']['key'] != keeper['base']['corpse_item']:
        raise ValueError('The Keeper corpse binding changed')

    # Read immutable donor objects, including XML, DAT and loader definitions.
    paths = (*corpses.SOURCE_HASHES, 'src/items/item.cpp')
    blobs = {path: crystal_blob(crystal, path) for path in paths}
    for path, digest in corpses.SOURCE_HASHES.items():
        if hashlib.sha256(blobs[path]).hexdigest() != digest:
            raise ValueError(f'Crystal loader source changed: {path}')
    if (b'uint32_t decayTime = 0;' not in blobs['src/items/items.hpp']
            or b'int32_t decayTo = -1;' not in blobs['src/items/items.hpp']
            or b'it.decayTo < 0 || it.decayTime == 0' not in blobs['src/items/item.cpp']):
        raise ValueError('Crystal corpse decay defaults changed')

    creature_path = 'data-global/monster/quests/wrath_of_the_emperor/the_keeper.lua'
    action_path = 'data-global/scripts/quests/wrath_of_the_emperor/actions_mission03_the_keeper.lua'
    creature = crystal_blob(crystal, creature_path)
    action = crystal_blob(crystal, action_path)
    if (clause_line(creature, b'monster.corpse = 11360') is None
            or clause_line(creature, b'monster.loot = {}') is None
            or clause_line(action, b'elseif item.itemid == 11360 then') is None
            or clause_line(action, b'player:addItem(11367, 1)') is None):
        raise ValueError('The Keeper corpse-use reward changed')

    page, = [page for page in read(wiki_cache)['pages'] if page['title'] == 'The Keeper']
    br_fields = wiki.infobox(page['text'])[1]
    if br_fields.get('loot') != '[[The Tail of the Keeper]] (após usar o corpo).':
        raise ValueError('The Keeper BR corpse-use evidence changed')
    with sqlite3.connect(archive.resolve().as_uri() + '?mode=ro', uri=True) as en:
        page_id, title, revised, text = en.execute(
            'SELECT page_id, title, revised, wikitext FROM pages WHERE title = ?',
            ('Wrath of the Emperor Quest/Spoiler',),
        ).fetchone()
    en_line = clause_line(text.encode(), b'use the corpse to get [[The Tail of the Keeper]]')
    if not en_line:
        raise ValueError('The Keeper English corpse-use evidence changed')

    admitted, manifests = load_admitted()
    membership = manifests['client-15.30']
    manifest, = [entry for entry in admitted['files'] if entry['label'] == 'client-15.30']
    if corpse_id not in {entry[0] for entry in membership['entries']}:
        raise ValueError('The Keeper corpse is absent from official appearances')
    profile = corpses.stage_quest_corpse(blobs, corpse_id, binding)
    return {
        'client_version': '15.30',
        'disposition': 'staged_for_corpse_use',
        'creature': keeper['base']['creature'],
        'records': [profile],
        'evidence': {
            'Crystal': {
                'revision': CRYSTAL,
                'class': 'OTS_HYPOTHESIS_ONLY',
                'files_sha256': {path: hashlib.sha256(raw).hexdigest() for path, raw in {
                    **blobs, creature_path: creature, action_path: action,
                }.items()},
                'xml_source_lines': corpses.xml_source_lines(blobs['data/items/items.xml'], {corpse_id}),
                'monster_corpse_line': clause_line(creature, b'monster.corpse = 11360'),
                'monster_empty_loot_line': clause_line(creature, b'monster.loot = {}'),
                'action_corpse_use_line': clause_line(action, b'elseif item.itemid == 11360 then'),
                'action_tail_reward_line': clause_line(action, b'player:addItem(11367, 1)'),
            },
            'BR': wiki_ref(page, page['text']) | {'line': wiki.field_lines(page['text'])['loot']},
            'English': {'page_id': page_id, 'title': title, 'timestamp': revised, 'line': en_line,
                        'sha256': hashlib.sha256(text.encode()).hexdigest()},
            'appearance_membership': {
                'path': 'imports/official/appearance-membership/' + manifest['manifest'],
                'sha256': manifest['manifest_sha256'],
            },
        },
    }


def crystal_blob(crystal, path):
    return subprocess.check_output(['git', '-C', str(crystal), 'show', f'{CRYSTAL}:{path}'])


def clause_line(body, clause):
    matches = [line for line, text in enumerate(body.splitlines(), 1) if clause in text]
    return matches[0] if len(matches) == 1 else None


def render(path, data, check):
    if 'bosses' in data:
        raw = render_census(data)
    else:
        raw = (json.dumps(data, ensure_ascii=False, indent=2) + '\n').encode()
    if check:
        if path.read_bytes() != raw:
            raise SystemExit(f't5-boss generated drift: {path}')
    else:
        path.write_bytes(raw)


def render_census(data):
    # Keep the large, generated roster diffable at one boss per line.
    roster = ',\n'.join('    ' + json.dumps(row, ensure_ascii=False) for row in data['bosses'])
    header = json.dumps({field: value for field, value in data.items() if field != 'bosses'},
                        indent=2, ensure_ascii=False)
    return (header[:-2] + ',\n  "bosses": [\n' + roster + '\n  ]\n}\n').encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--wiki-cache', type=Path, required=True)
    parser.add_argument('--capture-wiki', action='store_true')
    parser.add_argument('--english-archive', type=Path)
    parser.add_argument('--crystal', type=Path)
    parser.add_argument('--canary', type=Path)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.capture_wiki:
        if args.check:
            parser.error('--check uses the existing wiki capture')
        capture_wiki(args.wiki_cache)
        return
    if any(path is None for path in (args.english_archive, args.crystal, args.canary)):
        parser.error('--english-archive, --crystal and --canary are required for the census')
    census = build(args.wiki_cache, args.english_archive, args.crystal, args.canary)
    corpse = keeper_corpse(args.crystal, args.english_archive, args.wiki_cache, census)
    render(OUTPUT, census, args.check)
    render(QUEST_CORPSES, corpse, args.check)
    print(f"{'Checked' if args.check else 'Staged'} {len(corpse['records'])} quest corpse profile")
    print(census['counts'])


if __name__ == '__main__':
    main()

"""Generate the offline S06 acquisition audit from the captured category responses."""
import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
import sys
import unicodedata

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SNAPSHOT = HERE / 's06-wiki-catalogue.json'
OUTPUT = ROOT / 'docs/reference/content-prep/s06-cosmetic-population.json'
AUTHORING = 'content/cosmetics/outfits/authoring.json'
OUTFIT_EVIDENCE = ('docs/reference/content-prep/outfits-content-1/admission-evidence/'
                   'evidence-00000-00135.json')
TAMING = 'content/cosmetics/taming-native.json'
STORE = 'rulesets/economy/store/cosmetics.json'
ITEMS = 'tools/content-schema/native-gameplay/item-cosmetic-actions-native.json'
REWARDS = 'crates/gameplay/quests/src/quest/reward_callbacks.rs'
WORLD = 'crates/gameplay/quests/src/quest/world_callbacks.rs'
TASK_BOARD = 'crates/gameplay/quests/src/quest/task_board_catalogue.rs'
CRYSTAL_MOUNTS = ('https://github.com/zimbadev/crystalserver/blob/'
                  '201189f871d23597b82caf88fd611454a2ddefb8/data/XML/mounts.xml')
CATEGORIES = {
    cat: 'https://tibiawiki.com.br/api.php?action=query&list=categorymembers'
         f'&cmtitle=Category%3A{cat}&cmtype=page&cmlimit=500&format=json'
    for cat in ('Outfits', 'Montarias')
}
# Names that differ between the two independent indexes. Mount identity
# remains unresolved where these sources disagree about a look or version.
MOUNT_ALIASES = {
    'Alpha Demonosaur': 'Ancient Demonosaur',
    'Benevolent Coral Rhea': 'Coral Rhea',
    'Benevolent Eventide Nandu': 'Eventide Nandu',
    'Benevolent Savanna Ostrich': 'Savanna Ostrich',
    'Finished Bright Percht Sleigh': 'Bright Percht Sleigh Final',
    'Finished Cold Percht Sleigh': 'Cold Percht Sleigh Final',
    'Finished Dark Percht Sleigh': 'Dark Percht Sleigh Final',
    'Hell Demonosaur': 'Hellish Demonosaur',
    'Ripptor': 'Noxious Ripptor',
}


def read(path):
    return json.loads((ROOT / path).read_text(encoding='utf-8'))


def name_key(name):
    name = re.sub(r'\s*\((?:mount|montaria)\)$|\s+outfits?$', '', name, flags=re.I)
    folded = unicodedata.normalize('NFKD', name.casefold())
    return re.sub(r'[^a-z0-9]', '', folded)


def outfit_identity(row):
    return row['male']['id'], row['female']['id']


def outfit_pair(identity):
    # Acquisition belongs to the outfit. Some archived sex labels differ from
    # native authoring, so compare the pair without asserting a sex correction.
    return tuple(sorted(identity)) if all(isinstance(look, int) for look in identity) else None


def registered_quest_documents(path):
    registrations = (ROOT / path).read_text(encoding='utf-8').split('mod tests {', 1)[0]
    return sorted(set(re.findall(
        r'include_str!\(\s*"\.\./\.\./\.\./\.\./\.\./(content/quests/[^"]+)"',
        registrations,
    )))


def acquisition_routes(document):
    outfits = {r['key']: r for r in document['outfits']}
    mounts = {r['key']: r['look']['id'] for r in document['mounts']}
    routes = defaultdict(set)

    def add(identity, part, kind, path, key):
        routes[identity, part].add((kind, path, key))

    def outfit(key, part, kind, path, source):
        if key in outfits:
            add(outfit_pair(outfit_identity(outfits[key])), part, kind, path, source)

    for key, row in outfits.items():
        if row['starter_male'] or row['starter_female']:
            outfit(key, 0, 'starter', AUTHORING, key)
        for part in range(1, row['addon_count'] + 1):
            if (row['starter_addons_male'] | row['starter_addons_female']) & (1 << (part - 1)):
                outfit(key, part, 'starter', AUTHORING, key)

    for row in read(TAMING):
        add(mounts[row['mount_key']], 0, 'taming', TAMING,
            f"{row['item_key']} on {row['creature_key']}")

    store = read(STORE)
    for offer in store['offers']:
        key = offer['unlock_key']
        preview = offer['preview']
        if preview['key'] != key or offer['price'] <= 0:
            continue
        if preview['kind'] == 3 and key in mounts and store['source']['mount_looks'].get(key) == mounts[key]:
            add(mounts[key], 0, 'store', STORE, offer['key'])
        if (preview['kind'] == 2 and key in outfits
                and tuple(store['source']['outfit_looks'].get(key, ())) == outfit_identity(outfits[key])):
            for part in range(outfits[key]['addon_count'] + 1):
                outfit(key, part, 'store', STORE, offer['key'])

    grants = {r['grant_key']: r for r in document['grant_mappings']}
    admitted = {(r['item_key'], r['donor']) for r in document['item_acquisitions']}
    for rule in read(ITEMS)['rules']:
        item = f"oteryn:item.tibia.i{rule['item_id']}"
        if (rule['mode'].startswith('random_') or rule['donor'].startswith('data-crystal/scripts/special/')):
            if (item, rule['donor']) not in admitted:
                continue
        for choice in rule['choices']:
            for grant in choice.get('grants', []) + choice.get('complete_grants', []):
                mapping = grants.get(grant)
                if not mapping:
                    continue
                target = mapping['target']
                if target['kind'] == 'Mount':
                    add(mounts[target['mount_key']], 0, 'item_use', ITEMS, item)
                else:
                    outfit(target['outfit_key'], target.get('addon', 0), 'item_use', ITEMS, item)

    def outfit_reward(reward, include_base, kind, path, key):
        if reward:
            if include_base:
                outfit(reward['outfit'], 0, kind, path, key)
            for part in (1, 2):
                if reward['addons'] & (1 << (part - 1)):
                    outfit(reward['outfit'], part, kind, path, key)

    for path in registered_quest_documents(REWARDS):
        for callback in read(path).get('callbacks', []):
            kind = 'quest' if callback.get('world_claim') or callback.get('carried_item') else 'npc'
            for reward in [callback.get('outfit'), *callback.get('outfits', [])]:
                outfit_reward(reward, not callback.get('addon_only'), kind, path, callback['key'])

    for path in registered_quest_documents(WORLD):
        for callback in read(path).get('callbacks', []):
            effects = callback.get('effects', {})
            if not isinstance(effects, dict):
                continue
            outfit_reward(effects.get('outfit_reward'), True, 'quest', path, callback['key'])
            mount = effects.get('mount_reward')
            if mount and mount['mount'] in mounts:
                add(mounts[mount['mount']], 0, 'quest', path, callback['key'])

    # These source owners are implemented as native dispatch bindings.
    add(1417, 0, 'npc', 'crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs',
        'Tibiadrome selector 17')
    add((1206, 1207), 0, 'npc', 'crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs',
        'Tibiadrome selector 18')
    outfit('oteryn:outfit.newly_wed', 0, 'npc',
           'crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs', 'Lynda marriage')
    add(mounts['oteryn:content.mount.reliable_ram'], 0, 'quest',
        'crates/gameplay/quests/src/quest/targuna_ram.rs', 'Targuna hungry ram use')

    task_board = (ROOT / TASK_BOARD).read_text()
    for number, kind, look, addon in re.findall(
        r'id: (\d+),\s*kind: TaskBoardShopKind::(Mount|Outfit),.*?'
        r'appearance_or_item: (\d+),\s*addon: (\d+),', task_board, re.S
    ):
        if kind == 'Mount':
            add(int(look), 0, 'task_board', TASK_BOARD, number)
        else:
            for row in outfits.values():
                if int(look) in outfit_identity(row):
                    outfit(row['key'], int(addon), 'task_board', TASK_BOARD, number)

    return routes


def generate():
    snapshot = read(SNAPSHOT)
    document = read(AUTHORING)['document']
    routes = acquisition_routes(document)
    parts = []
    outfit_pages = {}
    for record in read(OUTFIT_EVIDENCE)['records']:
        facts = record['facts']
        name = facts['name']['value']
        _, page, revision = facts['name']['sources'][0]['source'].split(':')
        identity = (facts['male_look_type']['value'], facts['female_look_type']['value'])
        outfit_pages[name_key(name)] = (name, page, revision, identity)

    native_outfits = defaultdict(set)
    for row in document['outfits']:
        native_outfits[name_key(row['key'].rsplit('.', 1)[-1].replace('_', ' '))].add(outfit_identity(row))
    native_mounts = defaultdict(set)
    for row in document['mounts']:
        native_mounts[name_key(row['key'].rsplit('.', 1)[-1].replace('_', ' '))].add(row['look']['id'])
    donor_mounts = {name_key(k): look for k, look in snapshot['crystal_mount_looks'].items()}

    def append(family, name, refs, identity, part):
        matching = routes.get((identity, part)) if identity is not None else None
        parts.append({
            'kind': 'addon' if part else family,
            'name': name,
            **({'addon': part} if part else {}),
            'reference': refs,
            'oteryn': ([dict(kind=kind, file=path, key=key) for kind, path, key in sorted(matching)]
                       if matching else 'MISSING'),
        })

    def append_outfit(name, refs, identity):
        for part in range(3):
            append('outfit', name, refs, outfit_pair(identity) if identity else None, part)

    for page, title in snapshot['Outfits']:
        key = name_key(title)
        archived = outfit_pages.pop(key, None)
        refs = [f'https://tibiawiki.com.br/?curid={page}']
        candidates = native_outfits[key]
        identity = next(iter(candidates)) if len(candidates) == 1 else None
        if archived:
            _, _, revision, identity = archived
            refs.append(f'https://tibia.fandom.com/?oldid={revision}')
        append_outfit(title, refs, identity)
    for name, _, revision, identity in outfit_pages.values():
        append_outfit(name, [f'https://tibia.fandom.com/?oldid={revision}'], identity)

    for page, name in snapshot['Montarias']:
        refs = [f'https://tibiawiki.com.br/?curid={page}']
        key = name_key(MOUNT_ALIASES.get(name, name))
        candidates = set(native_mounts[key])
        if key in donor_mounts:
            refs.append(CRYSTAL_MOUNTS)
            candidates.add(donor_mounts[key])
        append('mount', name, refs, next(iter(candidates)) if len(candidates) == 1 else None, 0)

    return {
        'wiki_categories_retrieved': snapshot['retrieved'],
        'category_queries': CATEGORIES,
        'scope': ('Captured TibiaWiki BR categories plus English outfit archive. '
                  'Addon rows audit slots 1 and 2, including slots whose availability is unverified. '
                  'A listed route is an authored Oteryn acquisition binding. World access, upstream '
                  'item supply and per-character eligibility require separate verification. '
                  'MISSING means no binding verified by this audit.'),
        'rows': sorted(parts, key=lambda r: (r['kind'], r['name'].casefold(), r.get('addon', 0))),
    }


def render():
    data = generate()
    rows = ',\n'.join('    ' + json.dumps(row, ensure_ascii=False) for row in data.pop('rows'))
    return json.dumps(data, ensure_ascii=False, indent=2)[:-2] + f',\n  "rows": [\n{rows}\n  ]\n}}\n'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    rendered = render()
    if args.check:
        if not OUTPUT.exists() or OUTPUT.read_text(encoding='utf-8') != rendered:
            sys.exit(f'Stale S06 acquisition manifest: {OUTPUT}')
    else:
        OUTPUT.write_text(rendered, encoding='utf-8')


if __name__ == '__main__':
    main()

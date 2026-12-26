"""Refresh the live quest hash assertions from the canonical Rust loader."""
import argparse
import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
RULES = ROOT / 'crates/gameplay/quests/src/quest/reward_callbacks.rs'
TARGET = ROOT / 'crates/gameplay/quests/src/quest/reward_callbacks_tests.rs'
OUTFIT = 'oteryn:quest.outfit_and_addon_quests'
PINS = ROOT / 'content/quests/published-pins'


def definition_hashes(*arguments):
    return json.loads(subprocess.check_output([
        'cargo', 'run', '--locked', '--quiet', '-p', 'oteryn-gameplay-quests',
        '--example', 'quest_definition_hashes', '--', *arguments,
    ], cwd=ROOT, text=True))


def pin_rows():
    return [row for path in sorted(PINS.glob('r4_*.json'))
            for row in json.loads(path.read_text(encoding='utf-8'))['rows']]


def refresh_published_successor(quest, check):
    rows = pin_rows()
    predecessor, = [row['current'] for row in rows
                    if row['kind'] == 'gameplay' and row['quest'] == quest]
    current = definition_hashes(quest)[quest]
    if not re.fullmatch('[0-9a-f]{64}', current) or current == predecessor:
        raise ValueError(f'{quest} has no changed canonical definition')
    successors = [(row['unit'], row['train']) for row in rows
                  if row['kind'] == 'content_train_successor' and row['quest'] == quest]
    if (predecessor, current) not in successors:
        if check or successors:
            raise ValueError(f'missing or conflicting published successor for {quest}')
        target = PINS / 'r4_published.json'
        document = json.loads(target.read_text(encoding='utf-8'))
        entry = {'kind': 'content_train_successor', 'quest': quest,
                 'unit': predecessor, 'train': current}
        kinds = [row['kind'] for row in document['rows']]
        after = len(kinds) - kinds[::-1].index('content_train_successor')
        document['rows'].insert(after, entry)
        target.write_text(json.dumps(document, indent=2, ensure_ascii=False) + '\n',
                          encoding='utf-8')
    print(f'published quest successor: {quest} {predecessor} -> {current}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--published-successor', metavar='QUEST')
    args = parser.parse_args()
    if args.published_successor:
        refresh_published_successor(args.published_successor, args.check)
        return
    source = TARGET.read_text()
    start = source.index('    fn published_ungated_quest_hash_baseline()')
    end = source.index('    #[test]', start)
    baseline = source[start:end]
    pattern = re.compile(r'("(oteryn:quest\.[^"]+)",\s*(?://[^\n]*\n\s*)*")[0-9a-f]{64}("\s*,)')
    keys = [match[2] for match in pattern.finditer(baseline)]
    outfit_pins = re.findall(
        r'const OUTFIT_TRAIN_REWARDS_BEFORE_CITIZEN: [^\n]+::hash\(\s*b"([0-9a-f]{64})"',
        RULES.read_text(),
    )
    if not keys or OUTFIT in keys or len(set(keys)) != len(keys) or len(outfit_pins) != 1:
        raise ValueError('missing or ambiguous reward hash baseline declarations')
    # This pin identifies a historical definition and its exact saved defaults.
    if definition_hashes('--npc-predecessor', OUTFIT) != {OUTFIT: outfit_pins[0]}:
        raise ValueError('published Outfit predecessor drift')
    hashes = definition_hashes(*keys)
    if set(hashes) != set(keys) or any(not re.fullmatch('[0-9a-f]{64}', h) for h in hashes.values()):
        raise ValueError('canonical loader returned invalid quest hashes')
    refreshed = pattern.sub(lambda m: m[1] + hashes[m[2]] + m[3], baseline)
    updated = source[:start] + refreshed + source[end:]
    if args.check and updated != source:
        raise ValueError('stale reward hash baselines')
    if not args.check:
        TARGET.write_text(updated)
    print(f'reward quest hash baselines: {len(keys)} active definitions and the Outfit predecessor')


if __name__ == '__main__':
    main()

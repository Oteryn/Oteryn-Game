"""Refresh the live quest hash assertions from the canonical Rust loader."""
import argparse
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[3]
TARGET = ROOT / 'crates/gameplay/quests/src/quest/reward_callbacks.rs'
OUTFIT = 'oteryn:quest.outfit_and_addon_quests'
PUBLISHED = TARGET.with_name('published_quest_pins.rs')


def definition_hashes(*arguments):
    return json.loads(subprocess.check_output([
        'cargo', 'run', '--locked', '--quiet', '-p', 'oteryn-gameplay-quests',
        '--example', 'quest_definition_hashes', '--', *arguments,
    ], cwd=ROOT, text=True))


def refresh_published_successor(quest, check):
    source = PUBLISHED.read_text()
    start = source.index('const GAMEPLAY_PREDECESSORS:')
    end = source.index('\n];', start)
    predecessor, = re.findall(
        rf'"{re.escape(quest)}",\s*hash\(b"([0-9a-f]{{64}})"\)',
        source[start:end],
    )
    current = definition_hashes(quest)[quest]
    if not re.fullmatch('[0-9a-f]{64}', current) or current == predecessor:
        raise ValueError(f'{quest} has no changed canonical definition')
    start = source.index('const CONTENT_TRAIN_SUCCESSORS:')
    end = source.index('\n];', start)
    entry = (
        f'\n    (\n        "{quest}",\n'
        f'        hash(b"{predecessor}"),\n        hash(b"{current}"),\n    ),'
    )
    successors = source[start:end]
    if entry not in successors:
        if check or f'"{quest}",' in successors:
            raise ValueError(f'missing or conflicting published successor for {quest}')
        PUBLISHED.write_text(source[:end] + entry + source[end:])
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
        source,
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

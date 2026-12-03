"""Refresh the live quest hash assertions from the canonical Rust loader."""
import argparse
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[3]
TARGET = ROOT / 'crates/gameplay/quests/src/quest/reward_callbacks.rs'
OUTFIT = 'oteryn:quest.outfit_and_addon_quests'


def definition_hashes(*arguments):
    return json.loads(subprocess.check_output([
        'cargo', 'run', '--locked', '--quiet', '-p', 'oteryn-gameplay-quests',
        '--example', 'quest_definition_hashes', '--', *arguments,
    ], cwd=ROOT, text=True))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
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

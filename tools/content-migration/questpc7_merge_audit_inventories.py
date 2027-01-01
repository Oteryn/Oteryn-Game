#!/usr/bin/env python3
"""Refresh reviewed collector-merge fixture inventories without opening allowlists.

The allowlists remain closed. New entries require an explicit reviewed path below;
source scanning only verifies their Type2 tuple, never authorizes arbitrary sites.
"""
import hashlib
import json
import re
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def replace(path, before, after):
    target = ROOT / path
    text = target.read_text()
    if after in text:
        return
    if text.count(before) != 1:
        raise ValueError(f'inventory context drift: {path}: {before!r}')
    target.write_text(text.replace(before, after))


def check_callback_inventory(root=ROOT):
    """Verify the accepted callback partition without rewriting its runtime test."""
    main_path = 'content/quests/questpc7-world-callbacks.json'
    phase_path = 'content/quests/world-callbacks/feaster-phase-routes.json'

    def read_keys(path):
        document = json.loads((root / path).read_bytes())
        rows = document.get('callbacks')
        if (document.get('schema') != 1 or not isinstance(rows, list)
                or any(not isinstance(row, dict) or not isinstance(row.get('key'), str)
                       for row in rows)):
            raise ValueError(f'QUESTPC7_CALLBACK_DOCUMENT:{path}')
        keys = {row['key'] for row in rows}
        if len(keys) != len(rows):
            raise ValueError(f'QUESTPC7_CALLBACK_DUPLICATE:{path}')
        return keys

    main = read_keys(main_path)
    phase = read_keys(phase_path)
    # questpc7_feaster_programme.PHASE_ROUTE_KEYS owns exactly these routes.
    # A different two-key partition needs review even if its union is unchanged.
    phase_keys = {
        'oteryn:quest-callback/questpc7-feaster-entry',
        'oteryn:quest-callback/questpc7-feaster-purification-entry',
    }
    if phase != phase_keys:
        raise ValueError('QUESTPC7_CALLBACK_PHASE_OWNER')
    if main & phase:
        raise ValueError('QUESTPC7_CALLBACK_OWNER_OVERLAP')
    present = main | phase
    # q115 Blood Brothers callbacks join the main owner as one exact cohort;
    # the accepted legacy union below is checked without them.
    blood_brothers = {
        'oteryn:quest-callback/blood-brothers-arthei-tear',
        'oteryn:quest-callback/blood-brothers-blood-crystal',
        *(f'oteryn:quest-callback/blood-brothers-boreth-plant-{i}-{step}'
          for i in range(1, 4) for step in ('first', 'second', 'last')),
        'oteryn:quest-callback/blood-brothers-castle-book',
        *(f'oteryn:quest-callback/blood-brothers-lersatio-mirror-{i}-{side}'
          for i in range(1, 4) for side in (0, 1)),
        'oteryn:quest-callback/blood-brothers-marziel-blood',
    }
    if len(blood_brothers) != 19 or not blood_brothers <= main:
        raise ValueError('QUESTPC7_CALLBACK_BLOOD_BROTHERS')
    # q115 train 3 (4c62c3bf) adds an exact main-owner cohort: Hidden Threats
    # (18), Forgotten Knowledge (4), Grave Danger Zelos (21), and Grimvale (12).
    train3 = {key for key in main if key.startswith((
        'oteryn:quest-callback/hidden-threats/',
        'oteryn:quest-callback/questpc7-forgotten-lloyd-',
        'oteryn:quest-callback/questpc7-forgotten-replica-',
        'oteryn:quest-callback/questpc7-grave-zelos-corner-',
        'oteryn:quest-callback/questpc7-grave-zelos-lever',
        'oteryn:quest-callback/questpc7-grave-zelos-tunnel-',
        'oteryn:quest-callback/questpc7-grimvale-ancient-feud-',
    ))}
    train3_bytes = ('\n'.join(sorted(train3)) + '\n').encode('utf-8')
    if (len(train3) != 55 or hashlib.sha256(train3_bytes).hexdigest()
            != '65beadc774c320935c9d438de01e82d5e8ce1a66c8cba33569e8989e038a013f'):
        raise ValueError('QUESTPC7_CALLBACK_TRAIN3_KEYSET')
    # The Grave Danger boss levers, alcove wall and crackler lever are one exact cohort.
    boss_levers = {
        *(f'oteryn:quest-callback/questpc7-grave-{name}-lever'
          for name in ('azaram', 'krule', 'osam', 'scarlett')),
        'oteryn:quest-callback/questpc7-heart-crackler-lever',
        'oteryn:quest-callback/questpc7-grave-scarlett-wall',
    }
    if not boss_levers <= main:
        raise ValueError('QUESTPC7_CALLBACK_BOSS_LEVERS')
    # The Grave Danger ways back (city graves and the Zelos door) are one exact cohort.
    ways_back = {f'oteryn:quest-callback/questpc7-grave-{name}' for name in (
        *(f'return-{stage}' for stage in (0, 1, 2, 3, '4a', '4b', 5)),
        *(f'onward-{stage}' for stage in range(6)))}
    if not ways_back <= main:
        raise ValueError('QUESTPC7_CALLBACK_GRAVE_WAYS_BACK')
    # Require the additional machine independently of the 45 pinned Hero keys.
    machine = {'oteryn:quest-callback/hero-shared-lava-machine-8'}
    if not machine <= main:
        raise ValueError('QUESTPC7_CALLBACK_LAVA_MACHINE')
    present = present - machine - blood_brothers - train3 - boss_levers - ways_back
    sign_keys = {f'oteryn:quest-callback/questpc7-goblin-sign-{i}' for i in range(1, 4)}
    pond_keys = {'oteryn:quest-callback/questpc7-goblin-pond'} & present
    trunk_keys = {f'oteryn:quest-callback/questpc7-goblin-trunk-{i}{suffix}'
                  for i in range(1, 4) for suffix in ('','-last')} & present
    if len(trunk_keys) != 6:
        raise ValueError('QUESTPC7_CALLBACK_PARTIAL_TRUNKS')
    smith_keys = {
        'oteryn:quest-callback/authored-smith-cache',
        *(f'oteryn:quest-callback/authored-smith-cache-reward-{box}{suffix}'
          for box in ('talon','hammer','gold') for suffix in ('','-last')),
    }
    # Hero of Rathleton shared machines add 45 main-owner callbacks.
    expected = 151 + len(pond_keys) + len(trunk_keys) + len(smith_keys)
    if (not sign_keys <= present or not smith_keys <= present
            or (len(main - machine - blood_brothers - train3 - boss_levers - ways_back), len(phase), len(present)) != (163, 2, expected)
            or expected != 165):
        raise ValueError('QUESTPC7_CALLBACK_CLOSED_UNION')
    residual = present - sign_keys - pond_keys - trunk_keys - smith_keys
    if len(residual) != 148:
        raise ValueError('QUESTPC7_CALLBACK_CLOSED_RESIDUAL')
    # Accepted b7ccd5ad callback identities, independent of the generated split.
    # Sorted UTF-8 keys with a newline after every key retain the complete closed
    # union; replacing a residual key with a foreign key cannot pass by count.
    retired_smith = 'oteryn:quest-callback/authored-smith-cache-reward'
    # Hero of Rathleton shared machines are a separately pinned closed keyset.
    hero = {key for key in present if key.startswith('oteryn:quest-callback/hero-shared-')}
    hero_bytes = ('\n'.join(sorted(hero)) + '\n').encode('utf-8')
    if (len(hero) != 45 or hashlib.sha256(hero_bytes).hexdigest()
            != '4790186f8fa715eeb595e168c7fd02fa991acd46c812beecb67d33d1a9a6dd2c'):
        raise ValueError('QUESTPC7_CALLBACK_HERO_KEYSET')
    baseline = (present - hero - {key for key in smith_keys if key.startswith(retired_smith)}
                - {key for key in trunk_keys if key.endswith('-last')}) | {retired_smith}
    key_bytes = ('\n'.join(sorted(baseline)) + '\n').encode('utf-8')
    if hashlib.sha256(key_bytes).hexdigest() != '11dd258251746bc239c785e36605e8a8eb0a10b5b76d0303239b1195cb38bb9a':
        raise ValueError('QUESTPC7_CALLBACK_KEYSET')

    fixture = root / 'crates/gameplay/quests/src/quest/world_callbacks/outfit_tests.rs'
    text = fixture.read_text()
    marker = 'fn world_requirements_reject_unbounded_and_read_only_authority() -> Result<(), String> {'
    if text.count(marker) != 1:
        raise ValueError('QUESTPC7_CALLBACK_FIXTURE_OWNER')
    body = text.split(marker, 1)[1].split('\n#[test]', 1)[0]
    lines = [line.strip() for line in body.splitlines()]
    # The current test already checks both owners, their overlap and union.
    # Never replace it with the old monolithic parse(source)?.len() assertion.
    guards = (
        'let source = include_str!("../../../../../../content/quests/questpc7-world-callbacks.json");',
        'let callbacks = parse(source)?;',
        'let phase_callbacks = parse(include_str!(',
        '"../../../../../../content/quests/world-callbacks/feaster-phase-routes.json"',
        # The Rust counts include the 55 q115 train 3 callbacks, five boss levers and
        # the thirteen Grave Danger ways back.
        'assert_eq!((callbacks.len(), phase_callbacks.len()), (257, 2));',
        'assert!(keys.is_disjoint(&phase_keys));',
        'assert_eq!(keys.len() + phase_keys.len(), 259);',
    )
    if any(lines.count(guard) != 1 for guard in guards):
        raise ValueError('QUESTPC7_CALLBACK_FIXTURE_GUARD')
    return len(main), len(phase), len(main | phase), len(residual)


def main():
    base = 'crates/gameplay/durability/src/durability/'
    for name in ('tutorial_viola.rs',):
        source = (ROOT / base / name).read_text()
        assert 'INSERT INTO game_item_audit_outbox(' in source, name
        assert 'tuple.schema_revision()' in source and 'tuple.retention_profile_id()' in source, name
    path = base + 'item_mint_audit.rs'
    anchor = '                "crates/gameplay/durability/src/durability/reward_claim_mint.rs",\n'
    replace(path, anchor, anchor + ''.join(f'                "{base}{name}",\n' for name in (
        'tutorial_viola.rs',)))
    dispatch = 'crates/gameplay/dispatch/src/gameplay_transport/'
    fixture = (ROOT / dispatch / 'postgres_tests/newhaven_corruptor.rs').read_text()
    assert fixture.count('SeamRooms::new(None, Some(&room))') == 1
    anchor = '    ("gameplay_transport/postgres_tests/item_cosmetics.rs", 1),\n'
    replace(dispatch + 'bundle_gates_tests.rs', anchor, anchor +
            '    ("gameplay_transport/postgres_tests/newhaven_corruptor.rs", 1),\n')

    # Derive the quest-profile inventory from its closed, source-pinned producer.
    sys.path.insert(0, str(ROOT / 'tools/content-migration'))
    import qengine_reward_item_profiles as profiles
    proof = json.loads((ROOT / 'tools/content-schema/native-gameplay/qengine-reward-item-profiles.json').read_text())
    keys = {r['production_definition']['production_key'] for r in proof['records']}
    assert keys == {f'oteryn:item.tibia.i{i}' for i in profiles.IDS}
    equipment_path = ROOT / dispatch / 'equipment_effects_owner_tests/ability_tests.rs'
    previous = equipment_path.read_text()
    refreshed, matches = re.subn(r'assert_eq!\(added_keys\.len\(\), [0-9]+\);',
                                 f'assert_eq!(added_keys.len(), {len(keys)});', previous)
    assert matches == 1, 'quest-profile inventory assertion is missing or ambiguous'
    if refreshed != previous:
        equipment_path.write_text(refreshed)
    # Main #3034 qualifies Sugar Daddy alongside Primal. Preserve its exact
    # two-creature custody closure; the old one-creature repair is superseded.
    activation = (ROOT / 'crates/gameplay/content/src/content/native_gameplay/test_support/activation_fixture.rs').read_text()
    assert '(52, 328, 2)' in activation, 'main Sugar Daddy/Primal custody inventory drift'
    assert all(f'\"oteryn:creature.{name}\"' in activation for name in ('sugar_daddy', 'the_primal_menace'))

    # Count the merged registered union once: older cohort totals omit the
    # lane's Newhaven/recipe/source-custody overlays and overlap the pick.
    equipment = ROOT / dispatch / 'equipment_effects_owner_tests/ability_tests.rs'
    text = equipment.read_text()
    marsh_proof = ROOT / 'tools/content-schema/native-gameplay/questpc7-marsh-corpse-profiles.json'
    if marsh_proof.exists():
        marsh = json.loads(marsh_proof.read_bytes())['records']
        assert {r['production_definition']['production_key'] for r in marsh} == {
            f'oteryn:item.tibia.i{i}' for i in (17428, 17439, 17440, 17441)}
        assert len(marsh) == 4 and all(r['semantics']['temporal']['state'] == 'KNOWN' for r in marsh)
        row = '    ("QUESTPC7-MARSH-CORPSES", 4),\n'
        anchor = '    ("SRV9-MARRIAGE", 2),\n'
        if row not in equipment.read_text():
            replace(str(equipment.relative_to(ROOT)), anchor, anchor + row)
        text = equipment.read_text()
    slug_proof = ROOT / 'tools/content-schema/native-gameplay/questpc7-slug-corpse-profiles.json'
    if slug_proof.exists():
        slug = json.loads(slug_proof.read_bytes())['records']
        assert {r['production_definition']['production_key'] for r in slug} == {
            f'oteryn:item.tibia.i{i}' for i in (12526, 12533, 12534, 12535)}
        assert len(slug) == 4 and all(r['semantics']['temporal']['state'] == 'KNOWN' for r in slug)
        anchor = '    ("SRV9-MARRIAGE", 2),\n'
        row = '    ("QUESTPC7-SLUG-CORPSES", 4),\n'
        if row not in equipment.read_text():
            replace(str(equipment.relative_to(ROOT)), anchor, anchor + row)
        text = equipment.read_text()
    smith_corpses = json.loads((ROOT / 'tools/content-schema/native-gameplay/questpc7-smith-corpse-profiles.json').read_bytes())['records']
    assert {r['production_definition']['production_key'] for r in smith_corpses} == {f'oteryn:item.tibia.i{i}' for i in (4038,4039,4040,5977)}
    row = '    ("QUESTPC7-SMITH-CORPSES", 4),\n'
    if row not in equipment.read_text():
        replace(str(equipment.relative_to(ROOT)), '    ("QUESTPC7-HOT-FISHBURGER", 1),\n', '    ("QUESTPC7-HOT-FISHBURGER", 1),\n' + row)
    smith = json.loads((ROOT / 'tools/content-schema/native-gameplay/questpc7-smith-item-profile.json').read_bytes())['records']
    assert len(smith) == 1 and smith[0]['production_definition']['production_key'] == 'oteryn:item.tibia.i3208'
    assert smith[0]['semantics']['physical']['value']['weight'] == {'state':'KNOWN','value':6800}
    row = '    ("QUESTPC7-SMITH", 1),\n'
    if row not in equipment.read_text():
        replace(str(equipment.relative_to(ROOT)), '    ("QUESTPC7-HOT-FISHBURGER", 1),\n', '    ("QUESTPC7-HOT-FISHBURGER", 1),\n' + row)
    fish = json.loads((ROOT / 'tools/content-schema/native-gameplay/questpc7-hot-fishburger-profile.json').read_bytes())['records']
    assert len(fish) == 1 and fish[0]['production_definition']['production_key'] == 'oteryn:item.tibia.i9088'
    assert fish[0]['semantics']['physical']['value']['weight'] == {'state':'KNOWN','value':460}
    hot = json.loads((ROOT / 'tools/content-schema/native-gameplay/questpc7-hot-corpse-profiles.json').read_bytes())['records']
    assert {r['production_definition']['production_key'] for r in hot} == {f'oteryn:item.tibia.i{i}' for i in (4330,4331,4332,4363,4364,4365,6042,6053)}
    assert len(hot) == 8 and all(r['semantics']['temporal']['state'] == 'KNOWN' for r in hot)
    replace(str(equipment.relative_to(ROOT)), '    (\"SRV9-MARRIAGE\", 2),\n', '    (\"SRV9-MARRIAGE\", 2),\n    (\"QUESTPC7-HOT-CORPSES\", 8),\n')
    text = equipment.read_text()
    # Insert after the corpse cohort so the existing marriage/corpse anchor stays stable.
    if '    ("QUESTPC7-HOT-FISHBURGER", 1),\n' not in text:
        replace(str(equipment.relative_to(ROOT)), '    ("QUESTPC7-HOT-CORPSES", 8),\n', '    ("QUESTPC7-HOT-CORPSES", 8),\n    ("QUESTPC7-HOT-FISHBURGER", 1),\n')
        text = equipment.read_text()
    # Additive merge anchors can repeat these identical, closed lane cohorts.
    for name in ('QUESTPC7-MARSH-CORPSES', 'QUESTPC7-SLUG-CORPSES', 'QUESTPC7-HOT-CORPSES'):
        row = f'    ("{name}", {8 if name == "QUESTPC7-HOT-CORPSES" else 4}),\n'
        assert text.count(row) in (1, 2, 3), 'unexpected lane corpse cohort'
        if text.count(row) > 1:
            first = text.index(row) + len(row)
            text = text[:first] + text[first:].replace(row, '')
    equipment.write_text(text)
    body = text.split('const PROFILE_ADDITIONS:')[1].split('];')[0]
    other = sum(int(count) for name, count in re.findall(r'\("([^"\n]+)", (\d+)\)', body)
                if name != 'QUESTPC7-REGISTERED-UNION')
    document = json.loads((ROOT / 'content/items/definitions/spell-native-profiles.json').read_text())
    actual_keys = {r['production_definition']['production_key'] for r in document['records']}
    assert len(actual_keys) == len(document['records']) and keys <= actual_keys
    # Production from_manifest composes these pinned providers before admission.
    manifest = json.loads((ROOT / 'content/spells.manifest.json').read_text())
    for field in ('item_profile_updates', 'starting_loadout_item_profiles'):
        descriptor = manifest[field]
        path = (ROOT / 'content' / descriptor['path']).resolve()
        assert path.is_relative_to(ROOT)
        raw = path.read_bytes()
        assert hashlib.sha256(raw).hexdigest() == descriptor['sha256']
        records = json.loads(raw)['records']
        additions = {r['production_definition']['production_key'] for r in records}
        assert len(additions) == len(records)
        actual_keys |= additions
    from questpc7_merge_profile_delta import verify
    verify(ROOT, actual_keys)
    residual = len(actual_keys) - 432 - other - len(keys) + 1 - 26 - 23
    # Main adds 35 distinct profiles, 12 named cohort entries and seven shared
    # quest profiles; its floor/callback cohorts now own 49 previously grouped keys.
    # Main3034 and Hot add18/8 keys with matching named cohorts; net remainder stays97.
    expected_residual = 130 + 35 - 12 - 7 - 26 - 23
    assert residual == expected_residual == 97, 'review source-cohort changes before refreshing this closed union'
    row = f'    ("QUESTPC7-REGISTERED-UNION", {residual}),\n'
    replace(str(equipment.relative_to(ROOT)),
            '    ("QUESTPC7-REGISTERED-UNION", 130),\n', row)
    text = equipment.read_text()
    if row not in text:
        anchor = '    ("SRV9-MARRIAGE", 2),\n'
        replace(str(equipment.relative_to(ROOT)), anchor, anchor +
                '    // Merged source/custody cohorts, refreshed by questpc7_merge_audit_inventories.py.\n' + row)

    check_callback_inventory(ROOT)

    defaults = Counter()
    for path in sorted((ROOT / 'content/dialogues/quest-rules').glob('quest-batch3-*.json')):
        for track in json.loads(path.read_bytes())['tracks']:
            defaults[track['initial']] += 1
    assert defaults == {-1: 192, 0: 52}, 'review registered NPC source corpus changes'
    path = ROOT / 'crates/gameplay/quests/src/quest/npc_rules/tests.rs'
    text = path.read_text()
    marker = 'fn lane_npc_activation_keeps_exact_legacy_hashes_defaults_and_rejects_incompatible_rollback'
    prefix, body = text.split(marker, 1)
    old = 'assert_eq!(defaults, BTreeMap::from([(-1, 180), (0, 50)]));'
    new = f'assert_eq!(defaults, BTreeMap::from([(-1, {defaults[-1]}), (0, {defaults[0]})]));'
    if old in body:
        assert body.count(old) == 1
        body = body.replace(old, new, 1)
    else:
        assert new in body
    rendered = prefix + marker + body
    if rendered != text:
        path.write_text(rendered)


if __name__ == '__main__':
    main()

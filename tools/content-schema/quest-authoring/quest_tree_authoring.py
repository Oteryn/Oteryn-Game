"""Populate the data-only Quest tree from all authored source quest kinds.

Source aliases remain evidence. Canonical claims resolve only against their exact
committed provenance. This tool registers the scoped Quest family; it never declares runtime readiness.
"""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import re
from collections import Counter
from pathlib import Path

SOURCE = 'tools/content-schema/quest-authoring/samples/questlog/quests.json'
CLAIM_INDEX = 'content/interactions/reward_claims/index.json'
MANIFEST = 'tools/content-schema/quest-authoring/samples/chests/manifest.json'
READINESS = 'tools/content-schema/quest-authoring/samples/readiness/readiness.json'
GATES = 'tools/content-schema/quest-authoring/samples/doors/gates.json'
GATE_MANIFEST = 'tools/content-schema/quest-authoring/samples/doors/manifest.json'
PROGRESS = 'tools/content-schema/quest-authoring/samples/questlog/progress.json'
INTERACTIONS = 'tools/content-schema/quest-authoring/samples/interactions/interactions.json'
BUNDLE = 'tools/content-schema/quest-authoring/samples/source_migration/bundle.json'
INTERACTION_MANIFEST = 'tools/content-schema/quest-authoring/samples/interactions/manifest.json'
NATIVE_CLAIM_ALIASES = 'content/quests/native-reward-placement-aliases.json'
DIRECTORY = 'content/quests/definitions/'
REVISION = 'quest-r1'
SHARD_SIZE = 100
QUEST_KEY = re.compile(r'^oteryn:quest\.[a-z0-9_.-]+$')
CANONICAL_CLAIM_KEY = re.compile(r'^oteryn:reward-claim\.[a-z0-9_.-]+$')
ALAWAR_QUEST = 'oteryn:quest.alawar_s_vault_quest'
ALAWAR_KEY_CLAIM = 'oteryn:reward-claim.quest.key.id4502'
ALAWAR_SOURCE_HOLD = {'code': 'claim_native_lowering_missing',
                      'source_key': 'canary:reward-claim/quest/key/id4502'}
OUTLAW_QUEST = 'oteryn:quest.the_outlaw_camp_quest'
OUTLAW_OVERLAY = ('tools/content-schema/world-authoring/samples/'
                  'quest-chest-bindings/outlaw-camp.json')
BOTANY = 'oteryn:quest.an_interest_in_botany_quest'
BOTANY_CLAIM = 'oteryn:reward-claim.quest.u8_6.an_interest_in_botany.botany_almanach'
BOTANY_HOLD = {'code': 'claim_native_lowering_missing',
               'source_key': 'canary:reward-claim/quest/u8_6/an_interest_in_botany/botany_almanach'}
CALLBACK_COVERAGE = 'docs/repository/QUEST_CALLBACK_COVERAGE.json'
PARADOX_QUEST = 'oteryn:quest.the_paradox_tower_quest'
PARADOX_KEY_HOLD = {'code': 'claim_native_lowering_missing',
                    'source_key': 'canary:reward-claim/quest/key/id3899'}
BLIND_ENEMY = 'oteryn:quest.to_blind_the_enemy_quest'
BLIND_ENEMY_BAGS = (('bp1', 6255), ('bp2', 6256))
BLIND_ENEMY_CLAIM_SOURCE = 'canary:reward-claim/quest/u8_1/to_blind_the_enemy/'
EXPLORER_SOCIETY = 'oteryn:quest.the_explorer_society_quest'
EXPLORER_CLAIM_SOURCE = 'canary:reward-claim/quest/u7_6/explorer_society/'
NEW_FRONTIER = 'oteryn:quest.the_new_frontier_quest'
FRONTIER_POTION_SOURCE = 'canary:reward-claim/quest/u8_54/the_new_frontier/reward/potions'


def compact(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(',', ':')) + '\n'


def read(root, relative):
    return json.loads((root / relative).read_text(encoding='utf-8'))


def digest(root, relative):
    return hashlib.sha256((root / relative).read_bytes()).hexdigest()


def claim_catalogue(root):
    index = read(root, CLAIM_INDEX)
    claims = [row['definition'] for shard in index['shards'] for row in read(root, shard)['records']]
    # completion242 is a pinned SOURCE qualification, not the live MINT
    # admission. QUEST-FINISH promotes these exact full-charge Item identities
    # through the existing timed owner; retain their historical SOURCE holds,
    # as for UID6082 below, without changing the production claim definitions.
    full_charge_items = {f'oteryn:item.tibia.i{number}'
                         for number in (2874, 2881, 2882, 3048, 3054, 3056, 3082, 3083, 3084, 3085, 3284)}
    charge_source = read(root, 'tools/content-schema/reward-claim-authoring/source_charge_evidence.json')
    charge_leaves = {row['pilot_key'] for row in charge_source['rewards']
                     if row['source_count_argument'] == row['source_default_charges']}
    for claim in claims:
        if (claim['provenance']['pilot_key'] in charge_leaves and claim['readiness'] == 'ready'):
            claim['readiness'] = 'waiting_item_semantics'
        claim['_source_baseline_item_hold'] = any(
            binding.get('canonical_item', {}).get('key') in full_charge_items
            for binding in claim.get('source_variant', {}).get('item_bindings', [])
            if binding.get('canonical_item'))
        key = claim['identity']['key']
        if (key == 'oteryn:reward-claim.kv.legiondawnport'
                and claim.get('quest', {}).get('key') == 'canary:quest/sanctuary_of_the_lizard_god'):
            # NHPKG corrected the live Dawnport owner. The retained SOURCE
            # recipe still records UID 6006 under the historical quest name.
            placements = claim['placements']
            if (claim['provenance']['pilot_key'] != 'canary:reward-claim/kv/legiondawnport'
                    or len(placements) != 1
                    or {'server': 'crystalserver', 'unique_id': 6006}
                    not in placements[0]['source_binding']['legacy_unique_ids']):
                raise ValueError(f'{key}: Dawnport SOURCE claim selector changed')
            claim['quest'] = {
                **claim['quest'], 'key': 'canary:quest/newhaven_legion_helmet_quest',
            }
        if key in {
                'oteryn:reward-claim.kv.madmageroom3',
                'oteryn:reward-claim.kv.powerring2',
                'oteryn:reward-claim.kv.timering3',
                'oteryn:reward-claim.kv.trollcave1',
                'oteryn:reward-claim.kv.weddingring1'}:
            # W15b lowers the already normalized full-charge amulet through the
            # live RewardClaim owner. Keep completion242's historical SOURCE
            # witness independent of that native admission, just as the variant
            # claims retain their SOURCE holds beside native_contents.
            if claim['readiness'] == 'ready':
                claim['readiness'] = 'waiting_item_semantics'
        if key in {'oteryn:reward-claim.kv.desert2', 'oteryn:reward-claim.kv.triangletower',
                   'oteryn:reward-claim.kv.draconia1'} and not claim['data_holds']:
            # The new native bag projection does not rewrite the frozen SOURCE
            # witness that its necklace originally lacked Item qualification.
            item = {
                'oteryn:reward-claim.kv.desert2': 3084,
                'oteryn:reward-claim.kv.triangletower': 3083,
                'oteryn:reward-claim.kv.draconia1': 3284,
            }[key]
            claim['data_holds'] = [{'category': 'item', 'code': 'ITEM_SEMANTICS_MISSING',
                'item': f'oteryn:item.tibia.i{item}', 'placement_index': 0, 'reason': 'waiting',
                'reward_field': 'items', 'reward_index': 0}]
        # completion242 records the historical SOURCE frame, independently of
        # ITEMHOLD-Q's live Item/charge admissions. Keep canonical holds and native
        # contents intact; only the SOURCE compiler consumes this private view.
        historical = {
            'oteryn:reward-claim.kv.draconia1': ['item'],
            'oteryn:reward-claim.kv.fireaxe1': ['item'],
            'oteryn:reward-claim.kv.goblintemple2': ['item'],
            'oteryn:reward-claim.kv.ornamentedshield': ['item', 'source'],
            'oteryn:reward-claim.kv.present_box': ['item'],
            'oteryn:reward-claim.kv.triangletower': ['item'],
            'oteryn:reward-claim.quest.u7_9.dreamers_challenge.chests_wine': ['item'],
        }.get(claim['identity']['key'])
        if historical is not None:
            claim['_source_hold_categories'] = historical
    return claims


def source_identity(ref):
    return ref['key'], ref['revision']


def reconcile_tbi_lottery_ticket(records, claims):
    """Admit the already-lowered UID 6250 without changing the frozen SOURCE witness."""
    quest_key = 'oteryn:quest.secret_service_quest'
    claim_key = 'oteryn:reward-claim.quest.u8_1.secret_service.lottery_ticket'
    quest = next((row['definition'] for row in records
                  if row['definition']['identity']['key'] == quest_key), None)
    if quest is None:
        return
    claim = next(claim for claim in claims if claim['identity']['key'] == claim_key)
    native = claim['native_contents']
    projection, = native['placements']
    placement, = claim['placements']
    reward = placement['reward']
    item = {'family': 'Item', 'key': 'oteryn:item.tibia.i5956', 'revision': 'definition-r1'}
    source = claim['source_variant']['source_claim']
    if (claim['data_holds'] or claim['quest'] != quest['source_refs']['quest']
            or claim['quest'] != source['quest']
            or source['identity']['key'] != claim['provenance']['pilot_key']
            or source['identity']['revision'] != claim['provenance']['pilot_revision']
            or native['schema'] != 'OTERYN_NATIVE_CONTAINER_REWARD/v1'
            or native['revision'] != '201189f871d23597b82caf88fd611454a2ddefb8'
            or native['source_sha256'] != 'b073d546930a60adf511677f932e6e0d37df3a230313dc85c4b9253742325757'
            or projection['unique_id'] != 6250 or projection['contents']
            or projection['completion'] != {'kind': 'storage', 'key': 'Storage.Quest.U8_1.SecretService.LotteryTicket'}
            or projection['root'] != item or reward['items'] != [{'count': 1, 'item': item}]
            or reward['written_text']['item'] != item
            or hashlib.sha256(projection['root_text'].encode()).hexdigest() != reward['written_text']['text_ref']['sha256']
            or {'server': 'crystalserver', 'unique_id': 6250} not in placement['source_binding']['legacy_unique_ids']):
        raise ValueError('TBI lottery ticket native claim evidence differs')
    quest['missing_data'].remove({'code': 'claim_native_lowering_missing',
                                  'source_key': source['identity']['key']})

def reconcile_elvenbane_backpacks(records, claims):
    """The native chest owner already lowers these two exact source variants."""
    canonical_prefix = 'oteryn:reward-claim.quest.u8_1.to_blind_the_enemy.'
    resolved = set()
    for suffix, uid in BLIND_ENEMY_BAGS:
        key = canonical_prefix + suffix
        claim = next((row for row in claims if row['identity']['key'] == key), None)
        if claim is None or claim['provenance']['pilot_key'] != BLIND_ENEMY_CLAIM_SOURCE + suffix:
            raise ValueError(f'{key}: missing retained source identity')
        native = claim.get('native_contents', {})
        if (claim.get('definition_profile') != 'authored_variant_v1'
                or claim.get('native_admission') != 'WAITING_IMPLEMENTATION'
                or claim['readiness'] != 'waiting_implementation'
                or claim['data_holds']
                or claim['source_variant']['source_data']['status'] != 'COMPLETE'
                or native.get('schema') != 'OTERYN_NATIVE_CONTAINER_REWARD/v1'
                or native.get('revision') != '201189f871d23597b82caf88fd611454a2ddefb8'
                or native.get('source_sha256') != 'b073d546930a60adf511677f932e6e0d37df3a230313dc85c4b9253742325757'
                or len(native.get('placements', [])) != 1 or len(claim['placements']) != 1):
            raise ValueError(f'{key}: native container evidence changed')
        recipe, = native['placements']
        placement, = claim['placements']
        if (recipe['unique_id'] != uid
                or {'server': 'crystalserver', 'unique_id': uid} not in placement['source_binding']['legacy_unique_ids']
                or recipe['root'] != placement['reward']['container']
                or recipe['contents'] != placement['reward']['items']):
            raise ValueError(f'{key}: native container selector or contents changed')
        resolved.add(BLIND_ENEMY_CLAIM_SOURCE + suffix)
    quest = next(row['definition'] for row in records
                 if row['definition']['identity']['key'] == BLIND_ENEMY)
    # Run after the frozen SOURCE recipe receipt has seen its original holds.
    quest['missing_data'] = [row for row in quest['missing_data']
                             if not (row['code'] == 'claim_native_lowering_missing'
                                     and row.get('source_key') in resolved)]


# QCHK-3 exercised the exact text/filled-bag projections through the live
# chest owner. Keep the immutable variant definitions and resolve the three
# historical native-lowering holds only while those projections still match.
EXPLORER_NATIVE_CLAIMS = {
    'books/hengis': (6187, 2821, ()),
    'skull_of_ratha/bag1': (6083, 2853, (3026, 3207)),
    'skull_of_ratha/bag2': (6084, 2853, (3012, 3097)),
}


def explorer_claim_lowered(claim):
    source_key = claim['provenance']['pilot_key']
    if not source_key.startswith(EXPLORER_CLAIM_SOURCE):
        return False
    variant = source_key.removeprefix(EXPLORER_CLAIM_SOURCE)
    if claim['identity']['key'] != 'oteryn:reward-claim.quest.u7_6.explorer_society.' + variant.replace('/', '.'):
        return False
    expected = EXPLORER_NATIVE_CLAIMS.get(variant)
    native = claim.get('native_contents', {})
    placed = native.get('placements', [])
    if (expected is None or claim['data_holds'] or len(placed) != 1
            or native.get('schema') != 'OTERYN_NATIVE_CONTAINER_REWARD/v1'
            or native.get('revision') != '201189f871d23597b82caf88fd611454a2ddefb8'
            or native.get('source_sha256') != 'b073d546930a60adf511677f932e6e0d37df3a230313dc85c4b9253742325757'
            or claim.get('quest', {}).get('key') != 'canary:quest/the_explorer_society_quest'):
        return False
    uid, root, children = expected
    row = placed[0]
    return (
        row['unique_id'] == uid
        and row['root']['key'] == f'oteryn:item.tibia.i{root}'
        and [(item['item']['key'], item['count']) for item in row['contents']]
            == [(f'oteryn:item.tibia.i{child}', 1) for child in children]
        and (bool(children) or row.get('root_text', '').startswith('Diary of Hengis Wulfson'))
    )


def reconcile_explorer_claims(records, claims):
    resolved = {claim['provenance']['pilot_key'] for claim in claims
                if claim.get('definition_profile') == 'authored_variant_v1' and explorer_claim_lowered(claim)}
    quest = next(row['definition'] for row in records
                 if row['definition']['identity']['key'] == EXPLORER_SOCIETY)
    quest['missing_data'] = [hold for hold in quest['missing_data']
                             if not (hold['code'] == 'claim_native_lowering_missing'
                                     and hold.get('source_key') in resolved)]


def reconcile_ratha_rewards(records, claims):
    """Project the second Witch Hill bag into the recipe without another grant."""
    bag, = (claim for claim in claims if claim['identity']['key'] ==
            'oteryn:reward-claim.quest.u7_6.explorer_society.skull_of_ratha.bag2')
    if not explorer_claim_lowered(bag):
        raise ValueError('Skull of Ratha bag 6084 differs from Crystal')
    quest, = (row['definition'] for row in records
              if row['definition']['identity']['key'] == 'oteryn:quest.skull_of_ratha')
    recipe = quest['oteryn_recipe']['payload']['recipe']
    rewards = recipe['reward_intents']
    contents = bag['native_contents']['placements'][0]['contents']
    names = ('Wolf Tooth Chain', 'Dwarven Ring')
    if any(reward['name'] in names for reward in rewards):
        raise ValueError('Skull of Ratha second bag already represented')
    basement = next(i for i, reward in enumerate(rewards) if reward['name'] == 'Black Pearl')
    rewards[basement:basement] = [
        {'basis': 'CHOSEN_OTERYN_APPROXIMATION', 'kind': 'item', 'name': name,
         'item': child['item'], 'count': child['count']}
        for name, child in zip(names, contents, strict=True)
    ]
    recipe['source_notes'].append(
        'Witch Hill second bag (UID 6084), Wolf Tooth Chain and Dwarven Ring. '
        'Tibia Fandom Skull of Ratha Quest/Spoiler rev 749158, '
        'Crystal 201189f8 data-global/startup/tables/chest.lua:1224-1231.')


def reconcile_beregar_backpack(records, claims):
    """Resolve UID 6283 only after verification of the frozen SOURCE recipe."""
    key = 'oteryn:reward-claim.quest.u8_4.the_hidden_city_of_beregar.bpthe_undeath_stare'
    claim = next((row for row in claims if row['identity']['key'] == key), None)
    if claim is None or claim['data_holds']:
        return
    native = claim.get('native_contents', {})
    placements = native.get('placements', [])
    if (native.get('schema') != 'OTERYN_NATIVE_CONTAINER_REWARD/v1'
            or native.get('revision') != '201189f871d23597b82caf88fd611454a2ddefb8'
            or native.get('source_sha256') != 'b073d546930a60adf511677f932e6e0d37df3a230313dc85c4b9253742325757'
            or len(placements) != 1 or len(claim['placements']) != 1):
        return
    projection, = placements
    placement, = claim['placements']
    if (projection['unique_id'] != 6283
            or {'server': 'crystalserver', 'unique_id': 6283} not in placement['source_binding']['legacy_unique_ids']
            or projection['root'] != placement['reward']['container']
            or projection['contents'] != placement['reward']['items']):
        return
    quest, = (row['definition'] for row in records
              if row['definition']['identity']['key'] == 'oteryn:quest.the_hidden_city_of_beregar_quest')
    hold = {'code': 'claim_native_lowering_missing',
            'source_key': 'canary:reward-claim/quest/u8_4/the_hidden_city_of_beregar/bpthe_undeath_stare'}
    quest['missing_data'].remove(hold)


def build_records(quests, claims, readiness_reports=None, gates=None, gate_checks=None, source_data=None):
    """No guessed identity joins, missing requirements, quantities or readiness."""
    bindings = {}
    for claim in claims:
        provenance = claim['provenance']
        source = (provenance['pilot_key'], provenance['pilot_revision'])
        if source in bindings:
            raise ValueError(f'duplicate RewardClaim source identity: {source}')
        if not CANONICAL_CLAIM_KEY.fullmatch(claim['identity']['key']):
            raise ValueError('committed RewardClaim identity is not canonical')
        bindings[source] = claim
    records, identities = [], set()
    for quest in sorted(quests, key=lambda q: (q['kind'] != 'reward_only', q['identity']['key'])):
        # The converter has one identity per wiki quest, irrespective of source namespace.
        marker = quest['identity']['key'].split(':quest/', 1)[-1].replace('/', '.')
        key = f'oteryn:quest.{marker}'
        if ':quest/' not in quest['identity']['key'] or not QUEST_KEY.fullmatch(key):
            raise ValueError(f'unsupported source quest identity: {quest["identity"]}')
        if key in identities:
            raise ValueError(f'duplicate canonical Quest identity: {key}')
        identities.add(key)
        source_refs = {'quest': {'family': 'Quest', **copy.deepcopy(quest['identity'])}, 'claims': copy.deepcopy(quest['claims'])}
        canonical, issues, unresolved = [], [], []
        if quest['kind'] != 'storyline' and quest['shown_in_quest_log']:
            issues.append({'code': 'source_kind_log_flag_conflict'})
        report = readiness_reports.get(quest['identity']['key']) if readiness_reports is not None else None
        if readiness_reports is not None and report is None:
            issues.append({'code': 'source_readiness_missing'})
        if report:
            for gap, count in sorted(report['data_gaps'].items()):
                if count:
                    issues.append({'code': 'reported_source_gap', 'field': gap, 'count': count})
        bound_gates = [g for g in (gates or []) if g.get('quest') and source_identity(g['quest']) == source_identity(quest['identity'])]
        source_refs['gates'] = [{'family': 'Gate', **copy.deepcopy(g['identity'])} for g in bound_gates]
        gate_keys = {g['identity']['key'] for g in bound_gates}
        for check in (gate_checks or []):
            if check.get('destination') in gate_keys and check['status'] == 'unresolved_semantics':
                issues.append({'code': 'gate_source_gap', 'source_key': check['destination']})
        for ref in quest['claims']:
            if ref['family'] != 'RewardClaim':
                raise ValueError(f'{key}: non-RewardClaim source reference')
            claim = bindings.get(source_identity(ref))
            if claim is None:
                unresolved.append(copy.deepcopy(ref))
                issues.append({'code': 'claim_content_missing', 'source_key': ref['key']})
                continue
            owner = claim.get('quest')
            if not owner or owner['family'] != 'Quest' or source_identity(owner) != source_identity(quest['identity']):
                raise ValueError(f'{key}: committed claim owner does not match source quest: {ref["key"]}')
            canonical.append({'family': 'RewardClaim', **copy.deepcopy(claim['identity'])})
            if claim.get('definition_profile') == 'authored_variant_v1':
                issues.append({'code': 'claim_native_lowering_missing', 'source_key': ref['key']})
                categories = {hold['category'] for hold in claim['data_holds']}
                categories.update(claim.get('_source_hold_categories', []))
                if claim.get('_source_baseline_item_hold'):
                    categories.add('item')
                for category in sorted(categories):
                    code = {'source': 'claim_source_data_missing', 'item': 'claim_item_semantics_missing'}[category]
                    issues.append({'code': code, 'source_key': ref['key']})
            elif claim['readiness'] != 'ready':
                code = 'claim_native_lowering_missing' if claim['readiness'] == 'waiting_implementation' else 'claim_item_semantics_missing'
                issues.append({'code': code, 'source_key': ref['key']})
        requirements = copy.deepcopy(quest.get('requirements', {}))
        for field in ('premium', 'min_level'):
            if requirements.get(field) is None:
                issues.append({'code': 'requirement_unknown', 'field': field})
        if quest['kind'] == 'reward_only' and not quest['claims']:
            raise ValueError(f'{key}: reward_only Quest has no source claims')
        record = {
            'identity': {'key': key, 'revision': REVISION},
            'display_name': quest['display_name'], 'kind': quest['kind'],
            'shown_in_quest_log': quest['shown_in_quest_log'],
            'requirements': requirements, 'requirements_from_wiki': copy.deepcopy(quest.get('requirements_from_wiki', {})),
            'requirements_unparsed': copy.deepcopy(quest.get('requirements_unparsed', {})),
            'claims': canonical, 'unresolved_claims': unresolved,
            'readiness': 'waiting_data' if issues else 'definition_ready',
            'completeness': 'NOT_ASSESSED',
            'reported_source_readiness': copy.deepcopy(report) if report else None,
            'missing_data': issues, 'source_refs': source_refs,
            'classification': 'OTS_HYPOTHESIS_ONLY',
        }
        if quest['kind'] != 'reward_only':
            issues.append({'code': 'quest_native_lowering_missing'})
            record['readiness'] = 'waiting_data'
            record['source_data'] = copy.deepcopy((source_data or {}).get(quest['identity']['key'], {
                'quest': quest, 'progress': [], 'interactions': [], 'gates': bound_gates, 'interaction_source_conflicts': [], 'reference_gaps': []}))
            for gap in record['source_data']['reference_gaps']:
                issues.append({'code': 'source_reference_missing', 'source_key': gap['target_key']})
            record['native_lowering'] = {'state': 'WAITING_IMPLEMENTATION', 'canonical_progress_refs': [],
                'canonical_interaction_refs': [], 'reason': 'QuestState tracks, bounds, transitions and requested-by bindings have not been lowered'}
        if quest.get('wiki'):
            record['wiki'] = copy.deepcopy(quest['wiki'])
        records.append({'definition': record})
    return records


def monk_native_lowering(root):
    callbacks = [c for c in read(root, 'content/quests/world-callbacks.json')['callbacks']
                 if c['quest'] == 'oteryn:quest.the_way_of_the_monk_quest'
                 and c['key'].startswith('oteryn:quest-callback/monk-')]
    names = ('guidance', 'tranquility', 'respect', 'legacy', 'empathy', 'harmony',
             'power', 'knowledge', 'serenity', 'eternity')
    if {c['key'] for c in callbacks} != {'oteryn:quest-callback/monk-' + n for n in names}:
        raise ValueError('Monk lowering needs every mainland shrine')
    if any(not c.get('monk_reward') or not c.get('experience') for c in callbacks):
        raise ValueError('Monk lowering needs every shrine reward')
    rewards = read(root, 'content/quests/monk-pilgrimage.json')
    if rewards['schema'] != 'OTERYN_MONK_PILGRIMAGE/v1' or rewards['final_promotion_points'] != 10:
        raise ValueError('Monk lowering needs the final report reward')
    return {
        'state': 'READY',
        'canonical_interaction_refs': sorted([c['key'] for c in callbacks] + [
            'oteryn:quest-transition/monk-pilgrimage/' + step
            for step in ('invitation', 'start', 'finish')]),
        'canonical_progress_refs': sorted({s['track'] for c in callbacks for s in c['storage']} | {
            'oteryn:quest-progress/quest/u14_15/the_way_of_the_monk/shrines_count',
            'oteryn:quest-progress/quest/u14_15/the_way_of_the_monk/quest_line',
            'oteryn:quest-progress/monk-pilgrimage/final-report'}),
        'reason': 'MONKQUEST3: native NPC invitation/start/report, ten ordered level-gated world '
                  'callbacks, journal, transactional XP/spell/title/achievement rewards, durable '
                  'equipment entitlements through RewardClaim MINT and final Wheel points. '
                  'The frozen SOURCE facts and data-only recipe admission are unchanged.',
    }


NATIVE_CLAIM_SOURCE_HOLDS = {
    BLIND_ENEMY: {BLIND_ENEMY_CLAIM_SOURCE + suffix for suffix, _ in BLIND_ENEMY_BAGS},
    EXPLORER_SOCIETY: {EXPLORER_CLAIM_SOURCE + suffix for suffix in EXPLORER_NATIVE_CLAIMS},
    NEW_FRONTIER: {FRONTIER_POTION_SOURCE},
}


def restore_source_claim_holds(definition):
    key = definition['identity']['key']
    sources = NATIVE_CLAIM_SOURCE_HOLDS.get(key)
    if sources is None:
        return
    holds = definition['missing_data']
    retained = {row['source_key'] for row in holds if row['code'] == 'claim_native_lowering_missing'}
    if key == BLIND_ENEMY and 0 < len(retained & sources) < len(sources):
        raise ValueError('Elvenbane backpack evidence must reconcile both source holds')
    # Reverse the native projection in the same claim order used by build_records.
    following_claims = set()
    for ref in reversed(definition['source_refs']['claims']):
        source = ref['key']
        following_claims.add(source)
        if source not in sources or source in retained:
            continue
        index = next((i for i, row in enumerate(holds)
                      if row.get('source_key') in following_claims
                      or row['code'] in ('requirement_unknown', 'quest_native_lowering_missing',
                                         'source_reference_missing')), len(holds))
        holds.insert(index, {'code': 'claim_native_lowering_missing', 'source_key': source})


def outlaw_key_holds(definition):
    return [{'code': 'claim_native_lowering_missing', 'source_key': ref['key']}
            for ref in definition['source_refs']['claims']]


def restore_outlaw_source_holds(definition):
    if definition['identity']['key'] != OUTLAW_QUEST:
        return
    holds = outlaw_key_holds(definition)
    missing = definition['missing_data']
    if not any(hold in missing for hold in holds):
        # The native projection removes the consecutive key holds.
        # The frozen donor view keeps them immediately before the quest hold.
        at = missing.index({'code': 'quest_native_lowering_missing'})
        missing[at:at] = holds


def reconcile_botany_claim(root, definition, claims):
    """The Almanach is already delivered by the production chest owner."""
    refs = definition['source_refs']
    claim, = (c for c in claims if c['identity']['key'] == BOTANY_CLAIM)
    placement, = claim['placements']
    projection, = claim['native_contents']['placements']
    coverage, = (c for q in read(root, CALLBACK_COVERAGE)['quests']
                 if q['quest'] == refs['quest']['key']
                 for c in q['chests'] if c['claim'] == BOTANY_CLAIM)
    witnessed, = coverage['placements']
    reward, = placement['reward']['items']
    if (refs['claims'] != [{'family': 'RewardClaim', 'key': claim['provenance']['pilot_key'],
                            'revision': claim['provenance']['pilot_revision']}]
            or claim['quest'] != refs['quest'] or claim['data_holds']
            or coverage['status'] != 'dispatch_pg_qualified'
            or witnessed['position'] != placement['source_binding']['project_position']
            or not any(s['server'] == 'crystalserver' and s['unique_id'] == 6296
                       and s['reward_matches_current_source'] for s in witnessed['sources'])
            or projection['root'] != reward['item'] or reward['count'] != 1
            or reward['item']['key'] != 'oteryn:item.tibia.i11699'):
        raise ValueError('Botany Almanach native reward evidence differs')
    definition['missing_data'].remove(BOTANY_HOLD)
    if not definition['missing_data']:
        definition['readiness'] = 'definition_ready'


def restore_source_holds(definition):
    from quest_data_reconcile import restore
    from quest_native_witness import restore as restore_native_witness
    restore_native_witness(definition)
    restore(definition)
    if definition.get('definition_profile') == 'oteryn_authored_v1':
        return
    restore_source_claim_holds(definition)
    key = definition['identity']['key']
    if key == OUTLAW_QUEST:
        restore_outlaw_source_holds(definition)
        return
    if key not in (ALAWAR_QUEST, PARADOX_QUEST, BOTANY):
        return
    missing = definition['missing_data']
    if key == ALAWAR_QUEST and ALAWAR_SOURCE_HOLD not in missing:
        # The applied UID projection closes this delivery in the live Quest only.
        missing.append(copy.deepcopy(ALAWAR_SOURCE_HOLD))
    if key == PARADOX_QUEST and PARADOX_KEY_HOLD not in missing:
        at = missing.index({'code': 'quest_native_lowering_missing'})
        missing.insert(at, copy.deepcopy(PARADOX_KEY_HOLD))
    if key == BOTANY and BOTANY_HOLD not in missing:
        missing.append(copy.deepcopy(BOTANY_HOLD))
        definition['readiness'] = 'waiting_data'


def source_projection(root, records):
    """Validate and remove the compiled native annotations from the SOURCE view.

    Frozen SOURCE receipts still compare every original field byte for byte. Native
    annotations and reconciliations are compiler output. The SOURCE view retains
    the original holds and the selected data-only recipe.
    """
    result = copy.deepcopy(records)
    for row in result:
        definition = row['definition']
        restore_source_holds(definition)
        if definition['identity']['key'] != 'oteryn:quest.the_way_of_the_monk_quest':
            continue
        original = {'state': 'WAITING_IMPLEMENTATION', 'canonical_progress_refs': [],
                    'canonical_interaction_refs': [],
                    'reason': 'QuestState tracks, bounds, transitions and requested-by bindings have not been lowered'}
        if definition['native_lowering'] == original:
            continue
        if definition['native_lowering'] != monk_native_lowering(root):
            raise ValueError('native annotation differs from the callback compilation')
        definition['native_lowering'] = original
    return result


def validate(records, quests, claims, readiness_reports=None, gates=None, gate_checks=None, source_data=None):
    """Validate exact regenerated content, including source ownership and missing-data truth."""
    expected = build_records(quests, claims, readiness_reports, gates, gate_checks, source_data)
    errors = []
    try:
        source = source_projection(Path(__file__).resolve().parents[3], records)
    except ValueError as error:
        return [str(error)]
    if source != expected:
        errors.append('Quest records differ from the source-bound Quest projection')
    return errors


def registered(project, manifest, lock, count, paths):
    """Regenerate only this family using the existing tree authoring seal pattern."""
    project, manifest, lock = map(copy.deepcopy, (project, manifest, lock))
    if 'Quest' not in project['migrated_families']:
        project['migrated_families'].append('Quest')
    project['next_population_families'] = [f for f in project['next_population_families'] if f != 'Quest']
    manifest['families']['Quest'] = {'records': count, 'index': DIRECTORY + 'index.json'}
    managed = {entry['path'] for entry in manifest['managed_files']
               if entry['path'] != 'content/quests/item-key-resolution.json'}
    managed = {path for path in managed if not path.startswith(DIRECTORY)} | set(paths)
    manifest['managed_files'] = [{'path': path} for path in sorted(managed)]
    lock['family_counts']['Quest'] = count
    return project, manifest, lock


def bound_source_data(root, quests, gates):
    """Reuse SOURCE ownership joins; never turn aliases into production references."""
    from ots_readiness import join_interactions
    progress = read(root, PROGRESS)['progress']
    interactions = read(root, INTERACTIONS)['interactions']
    bundle = read(root, BUNDLE)
    conflicts = bundle['interaction_source_conflicts']
    joined = join_interactions(quests, progress, interactions)
    owners = {key: set(value) for key, value in joined.items()}
    for conflict in conflicts:
        key = conflict['interaction']
        for alternative in conflict['alternatives']:
            graph = alternative['interaction']
            projected = dict(graph, identity=dict(graph['identity'], key=key))
            owners[key].update(join_interactions(quests, progress, [projected])[key])
    result = {}
    for quest in quests:
        key = quest['identity']['key']
        tracks = {m['progress'] for m in quest.get('missions', [])}
        if quest.get('start'):
            tracks.add(quest['start']['progress'])
        selected = [p for p in progress if p['key'] in tracks or key in p['start_of']
                    or key in p.get('auxiliary_of', []) or any(m.startswith(key + '#') for m in p['missions'])]
        result[key] = {'quest': copy.deepcopy(quest), 'progress': copy.deepcopy(selected),
                       'interactions': [copy.deepcopy(i) for i in interactions if key in owners[i['identity']['key']]],
                       'gates': [copy.deepcopy(g) for g in gates if g.get('quest') and source_identity(g['quest']) == source_identity(quest['identity'])],
                       'interaction_source_conflicts': [copy.deepcopy(c) for c in conflicts if key in owners[c['interaction']]],
                       'reference_gaps': [copy.deepcopy(g) for g in bundle['reference_gaps'] if g['record_key'] == key
                                          or any(g['record_key'] == p['key'] for p in selected)
                                          or key in owners.get(g['record_key'], set())]}
    return result


def tree_validator():
    """Resolve the existing typed SOURCE schemas offline, with no copied vocabulary."""
    import jsonschema
    from referencing import Registry, Resource
    here = Path(__file__).parent
    registry = Registry()
    from quest_donor_attachment import derived_completion_schema
    from quest_item_keys import extend_completion_schema
    completion = json.loads((here / 'quest_completion.schema.json').read_text(encoding='utf-8'))
    completion = extend_completion_schema(here, completion)
    for schema in (derived_completion_schema(completion),
                   json.loads((here / 'quest_donor_attachment.schema.json').read_text(encoding='utf-8'))):
        registry = registry.with_resource(schema['$id'], Resource.from_contents(schema))
    for name in ('quest_content', 'quest_progress', 'interaction', 'quest_bundle', 'quest_completion'):
        schema = json.loads((here / (name + '.schema.json')).read_text(encoding='utf-8'))
        if name == 'quest_completion':
            schema = extend_completion_schema(here, schema)
        registry = registry.with_resource(schema['$id'], Resource.from_contents(schema))
    from quest_data_reconcile import extend_schema, source_schema
    reconciliation = source_schema()
    registry = registry.with_resource(reconciliation['$id'], Resource.from_contents(reconciliation))
    schema = json.loads((here / 'quest_tree.schema.json').read_text(encoding='utf-8'))
    extend_schema(schema)
    import quest_native_witness
    authored = json.loads((here / 'quest_authored.schema.json').read_text(encoding='utf-8'))
    witness = quest_native_witness.source_schema()
    quest_native_witness.extend_schemas(schema, authored, witness)
    for resource in (authored, witness):
        registry = registry.with_resource(resource['$id'], Resource.from_contents(resource))
    return jsonschema.Draft202012Validator(schema, registry=registry)


def reconcile_frontier_potion_claim(records, claims):
    """Clear the runtime hold only for the exact UID 6097 native container projection."""
    key = 'oteryn:reward-claim.quest.u8_54.the_new_frontier.reward.potions'
    claim = next((record for record in claims if record['identity']['key'] == key), None)
    if (claim is None or claim.get('definition_profile') != 'authored_variant_v1'
            or claim.get('readiness') != 'waiting_implementation' or claim['data_holds']
            or claim['source_variant']['source_data']['status'] != 'COMPLETE'):
        return
    def item(item_id):
        return {'family': 'Item', 'key': f'oteryn:item.tibia.i{item_id}', 'revision': 'definition-r1'}
    native = claim.get('native_contents')
    placement = {
        'unique_id': 6097, 'capacity': 20, 'line': 1324, 'root': item(2854),
        'completion': {'kind': 'storage', 'key': 'Storage.Quest.U8_54.TheNewFrontier.Reward.Potions'},
        'contents': [{'count': 1, 'item': item(id)} for id in (7439, 7440, 7443)],
    }
    if native != {
        'schema': 'OTERYN_NATIVE_CONTAINER_REWARD/v1',
        'revision': '201189f871d23597b82caf88fd611454a2ddefb8',
        'source_sha256': 'b073d546930a60adf511677f932e6e0d37df3a230313dc85c4b9253742325757',
        'placements': [placement],
    }:
        return
    if claim['provenance']['pilot_key'] != FRONTIER_POTION_SOURCE:
        return
    for row in records:
        definition = row['definition']
        if definition['identity']['key'] == NEW_FRONTIER:
            definition['missing_data'].remove({
                'code': 'claim_native_lowering_missing', 'source_key': FRONTIER_POTION_SOURCE,
            })


def reconcile_alawar_key_claim(root, records, claims):
    """Clear the live key-delivery hold after preserving the historical recipe witness."""
    claim = next(c for c in claims if c['identity']['key'] == ALAWAR_KEY_CLAIM)
    native = claim.get('native_contents', {})
    placements = native.get('placements', [])
    definition = next(row['definition'] for row in records if row['definition']['identity']['key'] == ALAWAR_QUEST)
    variant = claim.get('source_variant', {})
    capture = 'tools/content-schema/world-authoring/samples/quest-chest-bindings/qa-batch2.json'
    index = read(root, 'content/world/placements/index.json')
    bindings = index['source'].get('quest_chests', {}).get('captures', [])
    exact_placement = {'claim': ALAWAR_KEY_CLAIM, 'position': [32201, 31571, 10],
                       'appearance': 2472, 'unique': 5008, 'source_line': 435}
    if not (
        claim['quest'] == definition['source_refs']['quest']
        and claim['provenance']['pilot_key'] == ALAWAR_SOURCE_HOLD['source_key']
        and claim['definition_profile'] == 'authored_variant_v1'
        and claim['data_holds'] == []
        and variant.get('source_data', {}).get('status') == 'COMPLETE'
        and native.get('schema') == 'OTERYN_NATIVE_CONTAINER_REWARD/v1'
        and native.get('revision') == '201189f871d23597b82caf88fd611454a2ddefb8'
        and native.get('source_sha256') == digest(root, 'tools/content-schema/reward-claim-authoring/container_native_source.json')
        and len(placements) == 1
        and placements[0]['unique_id'] == exact_placement['unique']
        and placements[0]['contents'][0].get('key_number') == 4502
        and placements[0]['contents'][0]['item']['key'] == 'oteryn:item.tibia.i2970'
        and {'path': capture, 'sha256': digest(root, capture)} in bindings
        and exact_placement in read(root, capture)['bindings']
    ):
        raise ValueError('Alawar key 4502 lost its native claim or World placement evidence')
    definition['missing_data'].remove(ALAWAR_SOURCE_HOLD)


def reconcile_outlaw_key_holds(root, records, claims):
    """Reconcile the four historical holds against exact native key-USE evidence."""
    capture = read(root, OUTLAW_OVERLAY)
    if capture['journey']['quest'] != OUTLAW_QUEST:
        raise ValueError('Outlaw Camp key USE owner drift')
    (definition,) = [r['definition'] for r in records
                     if r['definition']['identity']['key'] == OUTLAW_QUEST]
    owner = definition['source_refs']['quest']
    (coverage,) = [r for r in read(root, CALLBACK_COVERAGE)['quests']
                   if r['quest'] == owner['key']]
    by_key = {c['identity']['key']: c for c in claims}
    proven = set()
    for source in capture['bindings']:
        claim = by_key[source['claim']]
        (placement,) = claim['placements']
        (proof,) = [p for p in coverage['chests'] if p['claim'] == source['claim']]
        (bound,) = proof['placements']
        position = dict(zip('xyz', source['position']))
        if (claim['quest'] != owner or claim['data_holds']
                or proof['status'] != 'dispatch_pg_qualified'
                or proof['reason'] != 'quest_catalogue_chests_qchk4_outlaw_camp_use_replay_and_refusal'
                or placement['appearance_tibia_id'] != source['appearance']
                or placement['source_binding']['project_position'] != position
                or bound['position'] != position
                or not any(p['server'] == 'crystalserver'
                           and p['unique_id'] == source['unique']
                           and p['reward_matches_current_source'] for p in bound['sources'])):
            raise ValueError('Outlaw Camp key USE evidence drift')
        proven.add(claim['provenance']['pilot_key'])
    holds = outlaw_key_holds(definition)
    missing = definition['missing_data']
    if len(proven) != 4 or proven != {h['source_key'] for h in holds} or not all(
            h in missing for h in holds):
        raise ValueError('Outlaw Camp key hold membership drift')
    definition['missing_data'] = [h for h in missing if h not in holds]


def reconcile_paradox_key(root, records, claims):
    """The existing key-mint owner serves this PG-qualified variant on the native map."""
    key = 'oteryn:reward-claim.quest.key.id3899'
    claim, = (row for row in claims if row['identity']['key'] == key)
    alias, = (row for row in read(root, NATIVE_CLAIM_ALIASES)['aliases'] if row['claim'] == key)
    placement, = claim['placements']
    binding = placement['source_binding']
    if (claim.get('definition_profile') != 'authored_variant_v1'
            or claim['data_holds']
            or claim['source_variant']['native_lowering']['pending_implementation']
                != ['KEY_REWARD_NATIVE_LOWERING_NOT_IMPLEMENTED']
            or placement['reward'].get('key_binding') != 'canary:door-key/3899'
            or alias['expected_revision'] != claim['identity']['revision']
            or alias['project_position'] != binding['project_position']
            or alias['appearance'] != placement['appearance_tibia_id']
            or {'server': 'crystalserver', 'unique_id': alias['expected_source_uid']}
                not in binding['legacy_unique_ids']):
        raise ValueError('Paradox key native placement evidence differs from the qualified claim')
    quest, = (row['definition'] for row in records
              if row['definition']['identity']['key'] == PARADOX_QUEST)
    # Preserve the original source witness and source digest attached above.
    if claim['provenance']['pilot_key'] != PARADOX_KEY_HOLD['source_key']:
        raise ValueError('Paradox key source identity differs from the historical hold')
    quest['missing_data'].remove(PARADOX_KEY_HOLD)


def reconcile_spirit_grounds(root, records):
    """Keep the original authored selection intact and publish the active scouting route."""
    source = 'content/quests/world-change-journals.json'
    program, = (p for p in read(root, source)['programs'] if p['key'] == 'spirit_grounds')
    recipe, = (row['definition']['recipe'] for row in records
               if row['definition']['identity']['key'] == program['quest'])
    stages = recipe['stages']
    if [s['key'] for s in stages] != ['s1', 's2', 's3', 's4']:
        raise ValueError('Spirit Grounds scouting stages differ')
    for stage, objective in zip(stages, program['journal']['objectives'], strict=True):
        stage['objective'] = objective
    stages[0]['targets'] = ['Spirit Gate Darama', 'Spirit Gate Ghostlands', 'Spirit Gate Vengoth']
    stages[1]['targets'] = sorted(
        counter['creature'].removeprefix('oteryn:creature.').replace('_', ' ').title()
        for counter in program['counters'])
    stages[2]['targets'] = ['Spirit Grounds return gate']
    recipe['repeat']['kind'] = program['repeat']
    recipe['adaptations'] = [
        'The daily gate and hunting population rotate independently. The wiki lists no known '
        'objective or achievement. Oteryn records one personal scouting run on return. '
        'Premium players can visit again to hunt.'
    ]
    recipe['source_notes'].append(source + '#spirit_grounds')


def expected_files(root, include_registration=False):
    quests = read(root, SOURCE)['quests']
    claims = claim_catalogue(root)
    reports = {q['quest']: q for q in read(root, READINESS)['quests']}
    gates = read(root, GATES)['gates']
    records = build_records(quests, claims, reports, gates, read(root, GATE_MANIFEST)['entries'], bound_source_data(root, quests, gates))
    from quest_completion_authoring import attach
    # The reviewed receipt covers the compiled annotation as part of the core.
    for row in records:
        if row['definition']['identity']['key'] == 'oteryn:quest.the_way_of_the_monk_quest':
            row['definition']['native_lowering'] = monk_native_lowering(root)
    records = attach(root, records)
    # Keep the digest-bound SOURCE compiler and original recipe witnesses intact.
    # This finite correction belongs to the chosen recipe projection only.
    from quest_recipe_followup import apply as apply_followup
    choices = [r['definition']['oteryn_recipe']['payload'] for r in records
               if 'oteryn_recipe' in r['definition']]
    choices, followup = apply_followup(root, choices)
    by_key = {r['identity']['key']: r for r in choices}
    for row in records:
        definition = row['definition']
        if definition['identity']['key'] == 'oteryn:quest.falconer_outfits_quest':
            definition['oteryn_recipe']['payload'] = by_key[definition['identity']['key']]
            definition['oteryn_recipe']['payload']['recipe']['source_notes'].append(
                'Chosen stage s1 classification corrected from talk to use for Task Board; '
                f'local evidence: {followup["path"]} SHA256={followup["sha256"]}. '
                'Original SOURCE holds and Native non-admission are preserved.')
    # Update chosen approximations from cached evidence without changing Source minima.
    from quest_requirement_followup import CLASSIC_PLACEMENTS, apply as apply_requirements, apply_draconia_tower_level
    records, _ = apply_requirements(root, records)
    apply_draconia_tower_level(root, records)
    from quest_reward_followup import apply as apply_reward_followup
    records, _ = apply_reward_followup(root, records)
    from quest_chosen_journal import apply as apply_chosen_journal
    records, _ = apply_chosen_journal(root, records)
    from authored_quest_authoring import build_records as authored_records
    records.extend(authored_records(root))
    from quest_donor_attachment import attach as attach_donor_data
    records = attach_donor_data(root, records)
    from quest_soul_war_followup import apply as apply_soul_war_followup
    records, _ = apply_soul_war_followup(root, records)
    reconcile_alawar_key_claim(root, records, claims)
    reconcile_paradox_key(root, records, claims)
    from quest_hive_born_followup import apply as apply_hive_born
    apply_hive_born(records)
    from quest_overhunting_followup import apply as apply_overhunting
    apply_overhunting(records)
    from quest_rotten_blood_followup import apply as apply_rotten_blood
    apply_rotten_blood(records)
    from quest_threatened_dreams_followup import apply as apply_threatened_dreams
    apply_threatened_dreams(records)
    from quest_within_the_tides_followup import apply as apply_within_the_tides
    apply_within_the_tides(records)
    reconcile_spirit_grounds(root, records)
    from quest_item_keys import catalogue, enrich, item_definitions, validate_references
    items = item_definitions(root)
    recipes = [row['definition'].get('recipe') or
               row['definition'].get('oteryn_recipe', {}).get('payload', {}).get('recipe')
               for row in records]
    recipes = [recipe for recipe in recipes if recipe is not None]
    index = catalogue(items)
    enrich(recipes, index)
    # Candidate-only terminal normalization turns some completion stages into
    # item actions. Include those extra projections in the same diagnostic.
    from quest_terminal_stage_refinements import load_packet, normalize_payload
    normalized_keys = set(load_packet(root)['canonical_keys'])
    extra_stages = []
    for row in records:
        payload = row['definition'].get('oteryn_recipe', {}).get('payload')
        if payload and payload['identity']['key'] in normalized_keys:
            normalized, _ = normalize_payload(root, payload)
            original = {stage['key']: stage for stage in payload['recipe']['stages']}
            extra_stages.extend(stage for stage in normalized['recipe']['stages']
                                if 'target_items' in stage and
                                'target_items' not in original.get(stage['key'], {}))
    resolution = enrich([*recipes, {'stages': extra_stages}], index)
    validate_references(records, items)
    # Reconcile native claim evidence after validating the frozen SOURCE holds.
    reconcile_elvenbane_backpacks(records, claims)
    reconcile_explorer_claims(records, claims)
    reconcile_frontier_potion_claim(records, claims)
    reconcile_outlaw_key_holds(root, records, claims)
    # Reconcile the served claim after attaching the frozen SOURCE recipe evidence.
    botany, = (r['definition'] for r in records if r['definition']['identity']['key'] == BOTANY)
    reconcile_botany_claim(root, botany, claims)
    # SOURCE selection and core digests were verified by attach() above.
    from quest_data_reconcile import apply as reconcile_data, SCHEMA_PATH, TOOLS
    import quest_native_witness
    from source_fix_guard import WORLD_CALLBACKS, frozen_compiler_path
    reconciliation_inputs = reconcile_data(root, records)
    witness_inputs = quest_native_witness.apply(root, records, claims)
    reconcile_ratha_rewards(records, claims)
    reconcile_beregar_backpack(records, claims)
    # Validate the historical claim witness before clearing its live lowering hold.
    reconcile_tbi_lottery_ticket(records, claims)
    files, shards = {'content/quests/item-key-resolution.json': compact(resolution)}, []
    for number, start in enumerate(range(0, len(records), SHARD_SIZE)):
        chunk = records[start:start + SHARD_SIZE]
        end = start + len(chunk) - 1
        path = f'{DIRECTORY}quests-{start:05d}-{end:05d}.json'
        shards.append(path)
        files[path] = compact({'schema': 'OTERYN_QUEST_TREE_SHARD/v1', 'family': 'Quest', 'shard': {'index': number, 'start': start, 'end': end, 'count': len(chunk)}, 'records': chunk})
    missing = Counter(issue['code'] for row in records for issue in row['definition']['missing_data'])
    by_kind = Counter(q['kind'] for q in quests)
    index = {
        'schema': 'OTERYN_FAMILY_INDEX/v1', 'family': 'Quest', 'population_state': 'POPULATED',
        'record_count': len(records), 'shards': shards, 'scope': 'source_quests_and_explicit_oteryn_recipes',
        'classification': 'SOURCE_AND_CHOSEN_OTERYN_DATA',
        'source_classification': 'OTS_HYPOTHESIS_ONLY',
        'readiness': dict(sorted(Counter(row['definition']['readiness'] for row in records).items())),
        'missing_data': dict(sorted(missing.items())),
        'chosen_source_completion': {'records': 242, 'scope': 'CHOSEN_OTERYN_RECIPE_ONLY', 'native_admission': 'WAITING_IMPLEMENTATION'},
        'definition_profiles': {'donor_source': len(quests), 'oteryn_authored_v1': len(records) - len(quests)},
        'catalogue_coverage': {'source_records': len(quests), 'included_records': len(quests), 'excluded_by_kind': {}, 'included_by_kind': dict(sorted(by_kind.items())), 'complete': True},
        'runtime_readiness': 'NOT_ASSESSED',
        'readiness_scope': 'definition_fields_and_known_source_gaps_only',
        'quest_completeness': 'NOT_ASSESSED',
        'authoring_source': {'path': SOURCE, 'sha256': digest(root, SOURCE)},
        'authoring_sources': [{'path': path, 'sha256': digest(root, frozen_compiler_path(root, path))}
                              for path in (SOURCE, CLAIM_INDEX, MANIFEST, READINESS, GATES, GATE_MANIFEST, INTERACTION_MANIFEST, PROGRESS, INTERACTIONS, BUNDLE,
            'tools/content-schema/quest-authoring/ots_readiness.py',
            'tools/content-schema/quest-authoring/quest_tree_authoring.py',
            OUTLAW_OVERLAY, CALLBACK_COVERAGE,
            'tools/content-schema/quest-authoring/quest_item_keys.py',
            'tools/content-schema/quest-authoring/quest_item_keys.schema.json',
            frozen_compiler_path(root, WORLD_CALLBACKS),
            NATIVE_CLAIM_ALIASES,
            'tools/content-schema/quest-authoring/quest_donor_attachment.py',
            'tools/content-schema/quest-authoring/quest_donor_attachment.schema.json',
            'tools/content-schema/quest-authoring/quest_requirement_followup.py',
            CLASSIC_PLACEMENTS,
            'tools/content-schema/quest-authoring/samples/recipe-followup/requirements.json',
            'tools/content-schema/quest-authoring/quest_chosen_journal.py',
            'tools/content-schema/quest-authoring/quest_chosen_journal.schema.json',
            'tools/content-schema/quest-authoring/quest_chosen_journal_attachment.schema.json',
            *[f'tools/content-schema/quest-authoring/samples/chosen-journal/{p}' for p in (
                'corrections.json', 'spike-choice.json', 'fox-correction.json', 'scarlett-completion.json')],
            'tools/content-schema/quest-authoring/quest_reward_followup.py',
            'tools/content-schema/quest-authoring/samples/recipe-followup/rewards.json',
            'tools/content-schema/quest-authoring/quest_donor_refinement_authoring.py',
            'tools/content-schema/quest-authoring/donor_semantic_rewards.py',
            'tools/content-schema/quest-authoring/quest_donor_reward_authoring.py',
            'tools/content-schema/quest-authoring/quest_donor_reward_qualify.py',
            *[f'tools/content-schema/quest-authoring/donor_sources/refinements/{p}' for p in (
                'conditions/builder.py', 'conditions/qualify.py', 'conditions/schema.json',
                'joins/builder.py', 'joins/schema.json',
                'joins_next/builder.py', 'joins_next/schema.json',
                'joins_next2/builder.py', 'joins_next2/schema.json',
                'entity_predicates/engine.py', 'entity_predicates/schema.json',
                'entity_values/getter_values.py', 'entity_values/dependency_model.py',
                'entity_values/getter-values.schema.json',
                'fields/builder.py', 'fields/schema.json', 'fields/proof-fixtures.json',
                'helpers/builder.py', 'helpers/schema.json',
                'composition/builder.py', 'composition/schema.json',
                'progress/builder.py', 'progress/schema.json',
                'progress_config/builder.py', 'progress_config/schema.json',
                'dialogue/quest_dialogue_links_all.py', 'dialogue/quest_dialogue_links_all.schema.json')],
            *[p.relative_to(root).as_posix() for p in sorted((root / 'tools/content-schema/quest-authoring/donor_sources/refinements/entity_values/dependency').glob('*')) if p.is_file()],
            *[f'tools/content-schema/quest-authoring/samples/donor-source/{p}' for p in (
                'semantic-conditions.json', 'semantic-conditions-qualification.json',
                'semantic-rewards.json', 'semantic-rewards-qualification.json',
                'components248/boss.json.gz', 'components248/events.json.gz', 'components248/other.json.gz',
                'refinements/conditions.json', 'refinements/conditions-qualification.json', 'refinements/guard-specs.json', 'refinements/mission-progress.json',
                'refinements/mission-progress-config.json',
                'refinements/joins.json', 'refinements/dialogue.json.gz', 'refinements/summary.json')],
            *[f'tools/content-schema/quest-authoring/{n}.schema.json' for n in ('quest_tree', 'quest_content', 'quest_progress', 'interaction', 'quest_bundle')],
            *read(root, CLAIM_INDEX)['shards'],
            'tools/content-schema/quest-authoring/quest_authored.schema.json',
            'tools/content-schema/quest-authoring/authored_quest_authoring.py',
            'tools/content-schema/quest-authoring/samples/authored68/selection.json',
            'tools/content-schema/quest-authoring/samples/authored68/baseline-rollout.json',
            'tools/content-schema/quest-authoring/samples/authored68/recipes.json',
            'tools/content-schema/quest-authoring/samples/authored68/wiki-access.json',
            'tools/content-schema/quest-authoring/quest_completion_authoring.py',
            'tools/content-schema/quest-authoring/quest_completion.schema.json',
            'tools/content-schema/quest-authoring/quest_enrichment_authoring.py',
            'tools/content-schema/quest-authoring/quest_enrichment.schema.json',
            'tools/content-schema/quest-authoring/quest_recipe_refinements.py',
            'tools/content-schema/quest-authoring/quest_recipe_followup.py',
            'tools/content-schema/quest-authoring/samples/recipe-followup/corrections.json',
            'tools/content-schema/quest-authoring/soul_war_reconstruction.schema.json',
            'tools/content-schema/quest-authoring/soul_war_reconstruction.py',
            'tools/content-schema/quest-authoring/quest_hive_born_followup.py',
            'tools/content-schema/quest-authoring/quest_overhunting_followup.py',
            'tools/content-schema/quest-authoring/quest_rotten_blood_followup.py',
            'tools/content-schema/quest-authoring/quest_soul_war_followup.py',
            'tools/content-schema/quest-authoring/quest_threatened_dreams_followup.py',
            'tools/content-schema/quest-authoring/quest_within_the_tides_followup.py',
            'tools/content-schema/quest-authoring/samples/soul-war-reconstruction/reconstruction.json',
            'tools/content-schema/quest-authoring/samples/soul-war-reconstruction/recipe-followup.json',
            'tools/content-schema/quest-authoring/samples/enrichment242/capture.json',
            'tools/content-schema/quest-authoring/samples/enrichment242/enrichment.json',
            'tools/content-schema/quest-authoring/samples/enrichment242/receipt.json',
            'tools/content-schema/quest-authoring/samples/refinements242/refinements.json',

            'tools/content-schema/quest-authoring/source_fix_guard.py',
            'tools/content-schema/quest-authoring/samples/completion242/source-fix-receipt.json',
            'tools/content-schema/quest-authoring/samples/completion242/source-fix-approval.json',
            'tools/content-schema/quest-authoring/samples/completion242/selection.json',
            'tools/content-schema/quest-authoring/samples/completion242/baseline-core-digests.json',
            'tools/content-schema/quest-authoring/samples/completion242/recipes.json',
            'tools/content-schema/quest-authoring/samples/wiki-source-all373/source-specs-373.json')],
        'source_refs': read(root, MANIFEST)['sources'],
        'contract': 'docs/architecture/OTERYN_FULL_GAME_CONTENT_AND_RULESET_TREE_V1.md',
    }
    if reconciliation_inputs or witness_inputs:
        for source in index['authoring_sources']:
            source['path'] = frozen_compiler_path(root, source['path'])
        active_paths = [TOOLS + 'quest_tree_authoring.py', TOOLS + 'source_fix_guard.py']
        if reconciliation_inputs:
            active_paths.extend((TOOLS + 'quest_data_reconcile.py', SCHEMA_PATH))
        if witness_inputs:
            active_paths.extend((TOOLS + 'authored_quest_authoring.py',
                                 TOOLS + 'quest_native_witness.py', quest_native_witness.SCHEMA_PATH))
        index['authoring_sources'].extend({'path': path, 'sha256': digest(root, path)} for path in active_paths)
        index['authoring_sources'].extend(reconciliation_inputs)
        index['authoring_sources'].extend(witness_inputs)
    if frozen_compiler_path(root, WORLD_CALLBACKS) != WORLD_CALLBACKS:
        index['authoring_sources'].append({'path': WORLD_CALLBACKS, 'sha256': digest(root, WORLD_CALLBACKS)})
    if witness_inputs:
        index['native_witnesses'] = dict(sorted(Counter(
            witness['status'] for row in records
            for witness in row['definition'].get('native_witness', {}).get('witnesses', [])
        ).items()))
    files[DIRECTORY + 'index.json'] = compact(index)
    if include_registration:
        values = registered(read(root, 'content/project.json'), read(root, 'content/manifest.json'), read(root, 'content/content.lock.json'), len(records), [path for path in files if path.startswith(DIRECTORY)])
        for path, value in zip(('content/project.json', 'content/manifest.json', 'content/content.lock.json'), values):
            files[path] = json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + '\n'
    validator = tree_validator()
    for path in shards:
        validator.validate(json.loads(files[path]))
    return files


def validate_source_packet(packet, root):
    """Resolve the existing Quest vocabulary locally, without network retrieval."""
    import jsonschema
    from referencing import Registry, Resource
    schema_path = Path(__file__).with_name('quest_source_packet.schema.json')
    schema = json.loads(schema_path.read_text(encoding='utf-8'))
    source_schema = read(root, 'tools/content-schema/quest-authoring/quest_content.schema.json')
    registry = Registry().with_resource(source_schema['$id'], Resource.from_contents(source_schema))
    jsonschema.Draft202012Validator(schema, registry=registry).validate(packet)
    source_quests = [record['source_quest'] for record in packet['records']]
    identities = [quest['identity']['key'] for quest in source_quests]
    if len(identities) != len(set(identities)):
        raise ValueError('source packet contains duplicate Quest identities')
    if packet['record_count'] != len(source_quests):
        raise ValueError('source packet record_count differs from actual records')
    if packet['by_kind'] != dict(sorted(Counter(q['kind'] for q in source_quests).items())):
        raise ValueError('source packet by_kind differs from actual records')
    if packet['source_schema_sha256'] != digest(root, packet['source_schema']):
        raise ValueError('source packet Quest schema digest differs from its local binding')
    for record in packet['records']:
        report = record['reported_source_readiness']
        quest = record['source_quest']
        if report and (report['quest'] != quest['identity']['key'] or report['kind'] != quest['kind']):
            raise ValueError('source packet readiness report does not bind to its quest')


def source_catalogue_packet(root):
    """All source quest kinds in full original shape; no canonical admission claims."""
    source = read(root, SOURCE)
    reports = {q['quest']: q for q in read(root, READINESS)['quests']}
    packet = {
        'schema': 'OTERYN_QUEST_SOURCE_MIGRATION_PACKET/v1',
        'classification': 'OTS_HYPOTHESIS_ONLY',
        'record_count': len(source['quests']),
        'by_kind': dict(sorted(Counter(q['kind'] for q in source['quests']).items())),
        'canonical_admission': 'NOT_ASSESSED', 'quest_completeness': 'NOT_ASSESSED',
        'source_schema': 'tools/content-schema/quest-authoring/quest_content.schema.json',
        'source_schema_sha256': digest(root, 'tools/content-schema/quest-authoring/quest_content.schema.json'),
        'source_refs': [
            {'path': path, 'sha256': digest(root, path)} for path in
            (SOURCE, READINESS, GATES, GATE_MANIFEST, INTERACTION_MANIFEST,
             'tools/content-schema/quest-authoring/samples/questlog/progress.json',
             'tools/content-schema/quest-authoring/samples/interactions/interactions.json',
             'tools/content-schema/quest-authoring/quest_content.schema.json',
             'tools/content-schema/quest-authoring/samples/questlog/manifest.json',
             'tools/content-schema/quest-authoring/samples/chests/claims.json',
             'tools/content-schema/quest-authoring/samples/chests/manifest.json')
        ],
        'records': [
            {'source_quest': copy.deepcopy(q), 'reported_source_readiness': copy.deepcopy(reports.get(q['identity']['key']))}
            for q in source['quests']
        ],
    }
    validate_source_packet(packet, root)
    return packet


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('command', choices=['content'], nargs='?', default='content')
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument('--output', type=Path, help='output root for Quest shards/index and regenerated family registries')
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--source-packet', type=Path, help='optional full source catalogue packet; no canonical readiness')
    args = parser.parse_args()
    files = expected_files(args.root, include_registration=True)
    output = args.output or args.root
    differences = []
    managed = set(files)
    for old in (output / DIRECTORY).glob('quests-*.json'):
        if not re.fullmatch(r'quests-[0-9]{5}-[0-9]{5}\.json', old.name):
            continue
        if old.relative_to(output).as_posix() not in managed:
            if args.check:
                differences.append(old.relative_to(output).as_posix())
            else:
                old.unlink()
    for relative, text in files.items():
        path = output / relative
        if args.check:
            if not path.exists() or path.read_text(encoding='utf-8') != text:
                differences.append(relative)
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(text.encode('utf-8'))
    if differences:
        parser.exit(1, 'Quest tree differences: ' + ', '.join(differences) + '\n')
    if args.source_packet:
        packet = compact(source_catalogue_packet(args.root))
        if args.check:
            if not args.source_packet.exists() or args.source_packet.read_text(encoding='utf-8') != packet:
                parser.exit(1, 'Quest source packet differs from current inputs\n')
        else:
            args.source_packet.parent.mkdir(parents=True, exist_ok=True)
            args.source_packet.write_bytes(packet.encode('utf-8'))
    print(f'Quest tree: {len(files)-5} shards; check={args.check}; family registries regenerated')


if __name__ == '__main__':
    main()

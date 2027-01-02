"""Build an unactivated completion candidate for the accepted QuestState loader.

The production Source lowering remains untouched. This candidate starts from an
exact current-main catalogue, adds chosen authored stage counters and applies
five finite Source-proved effect refinements. It does not supply event callers.
"""
from __future__ import annotations

import argparse
import copy
import hashlib
import importlib.util
import json
from pathlib import Path

from native_talk_binding_evidence import apply_native_talk_bindings, canonical_definitions
import quest_rotten_blood_followup as rotten_blood
import quest_threatened_dreams_followup as threatened_dreams

TOOL = 'tools/content-schema/quest-authoring/'
MAIN = 'ad7a08f96caa4e7bd0e7fa90c67b39229d637277'
BASE = TOOL + 'samples/state-effect-refinements/main-state.json'
BASE_SHA = 'c82b7e6e32456527e2c90d54c28573ebde89e0db73dc926ca3a937be1a0ad649'
OUTPUT = 'content/quests/missions/quest-state-completion-candidate.json'
RECEIPT = 'content/quests/missions/completion-candidate.json'
STAGES = TOOL + 'samples/server-completion/chosen-progress/builder.py'
SOURCE_STAGES = TOOL + 'samples/server-completion/chosen-source-progress/builder.py'
TERMINAL_REFINEMENTS = TOOL + 'quest_terminal_stage_refinements.py'
REFINE = TOOL + 'samples/state-effect-refinements/effect_refinements.py'
EVENTS = TOOL + 'samples/server-completion/events-rewards/packet.json'
EVENTS_SHA = '4b77071f3e44e90c64260c4db6830c5acab7f0142627d9819d2b4266c6d100a1'
EVENT_CORRECTIONS = TOOL + 'samples/server-completion/events-rewards/corrections.json'
EVENT_CORRECTIONS_SHA = 'a68d889f319fec1221cf86c92d4a354ca53acb301935834992ddf23fd0373902'
SOURCE_EVENTS = TOOL + 'samples/server-completion/chosen-source-events-rewards/packet.json'
SOURCE_EVENTS_SHA = 'e190458e990fac009bbfc12c1d24b0ff1dae7092c6ad2555e03ac998d3795cef'
NPC = TOOL + 'samples/server-completion/npc-dialogue/candidates.json'
NPC_SHA = 'e72477218339f8c2527706ec877750823014843566e13bc0a134ccaf6e4b2286'
PLAN = 'content/quests/missions/completion-binding-plan.json'


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(',', ':')) + '\n').encode()


def module(root, path, name):
    spec = importlib.util.spec_from_file_location(name, root / path)
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


def pinned(root, path, expected_sha):
    raw = (root / path).read_bytes()
    if sha(raw) != expected_sha:
        raise ValueError('Approved binding packet drift: ' + path)
    return json.loads(raw)


def apply_event_corrections(root, choices, events):
    raw = (root / EVENT_CORRECTIONS).read_bytes()
    if sha(raw) != EVENT_CORRECTIONS_SHA:
        raise ValueError('Approved event-count correction packet drift')
    packet = json.loads(raw)
    if (packet.get('schema') != 'OTERYN_AUTHORED_EVENT_COUNT_CORRECTIONS/v1'
            or packet.get('runtime_enabled') is not False
            or packet.get('native_admission') is not False
            or packet.get('source_holds_preserved') is not True
            or packet.get('baseline_events_sha256') != EVENTS_SHA):
        raise ValueError('Event-count correction packet scope differs')
    result = copy.deepcopy(events)
    event_rows = {q['quest_ref']['key']: q for q in result['records']}
    chosen = {q['quest']: {t['source']['chosen_stage']['key']: t['source']['chosen_stage']
                           for t in q['transitions']} for q in choices['quests']}
    seen = set()
    for change in packet.get('corrections', []):
        key = (change['quest'], change['stage'])
        if key in seen or change['quest'] not in event_rows or change['quest'] not in chosen:
            raise ValueError('Unknown or duplicate event-count correction')
        seen.add(key)
        current = chosen[change['quest']].get(change['stage'])
        if current is None or (current['kind'], current['count']) != (change['new_kind'], change['new_count']):
            raise ValueError('Corrected chosen stage differs from current recipe')
        event = next((s for s in event_rows[change['quest']]['stages']
                      if s['stage_key'] == change['stage']), None)
        if event is None or (event['kind'], event['count']) != (change['old_kind'], change['old_count']):
            raise ValueError('Historical event/count fence differs')
        event['kind'], event['count'] = change['new_kind'], change['new_count']
    expected = {('oteryn:quest.authored.make_believe_quest', 's8'),
                ('oteryn:quest.authored.make_believe_quest', 's14')}
    if seen != expected:
        raise ValueError('Expected exactly the two Make Believe count corrections')
    return result, {'path': EVENT_CORRECTIONS, 'sha256': EVENT_CORRECTIONS_SHA}


def binding_plan(choices, events, npc, event_followup, source_choices, source_events):
    event_rows = {q['quest_ref']['key']: q for q in events['records']}
    source_event_rows = {q['quest_ref']['key']: q for q in source_events['records']}
    npc_rows = {(r['quest']['key'], r['stage']): r for r in npc['records']}
    if (len(event_rows) != 68 or len(source_event_rows) != 236
            or len(npc_rows) != len(npc['records'])):
        raise ValueError('Duplicate or missing binding owner')
    records = []
    for quest in choices['quests']:
        owner = quest['quest']
        event = event_rows[owner]
        by_stage = {s['stage_key']: s for s in event['stages']}
        rows = []
        for transition in quest['transitions']:
            stage = transition['source']['chosen_stage']
            intent = by_stage[stage['key']]
            if intent['kind'] != stage['kind'] or intent['count'] != stage['count']:
                raise ValueError('Chosen event/count mismatch')
            dialogue = npc_rows.get((owner, stage['key']))
            if (stage['kind'] == 'talk') != (dialogue is not None):
                raise ValueError('Talk stage binding inventory differs')
            rows.append({
                'stage_key': stage['key'],
                'quest_transition_key': transition['key'],
                'event_identity_associations': intent,
                'NPC_dialogue_candidates': dialogue,
                'selected_NPC_branch': None,
                'native_dispatch_binding': None,
                'runtime_enabled': False,
            })
        records.append({
            'quest': owner, 'stages': rows,
            'reward_identity_associations': event['reward_intents'],
            'native_reward_delivery_binding': None,
            'runtime_enabled': False,
        })
    for quest in source_choices['quests'] + source_choices['overlays']:
        owner = quest['quest']
        event = source_event_rows[owner]
        by_stage = {s['stage_key']: s for s in event['stages']}
        rows = []
        for transition in quest['transitions']:
            stage = transition['source']['chosen_stage']
            intent = by_stage[stage['key']]
            if intent['kind'] != stage['kind'] or intent['count'] != stage['count']:
                raise ValueError('Chosen source event/count mismatch')
            rows.append({
                'stage_key': stage['key'],
                'quest_transition_key': transition['key'],
                'event_identity_associations': intent,
                'NPC_dialogue_candidates': None,
                'selected_NPC_branch': None,
                'native_dispatch_binding': None,
                'runtime_enabled': False,
            })
        records.append({
            'quest': owner, 'stages': rows,
            'reward_identity_associations': event['reward_intents'],
            'native_reward_delivery_binding': None,
            'runtime_enabled': False,
        })
    import galthen_native_kills
    galthen_native_kills.bind_selected_plan(records)
    return {
        'schema': 'OTERYN_QUEST_COMPLETION_BINDING_PLAN/v1',
        'runtime_enabled': False,
        'counts': {'quests': len(records), 'stages': sum(len(q['stages']) for q in records)},
        'input_packets': [
            {'path': EVENTS, 'sha256': EVENTS_SHA},
            event_followup,
            {'path': SOURCE_EVENTS, 'sha256': SOURCE_EVENTS_SHA},
            {'path': NPC, 'sha256': NPC_SHA},
        ],
        'limits': [
            'Identity associations and derived branch candidates are not executable bindings',
            'Chosen-source talk stages intentionally have no selected dialogue branch',
            'Transition keys refer to the actual typed progress candidate, not a new family',
            'The finite event overlay corrects chosen occurrence counts only; historical target identity associations remain non-executable evidence',
        ],
        'records': records,
    }


def expected(root):
    raw = (root / BASE).read_bytes()
    if sha(raw) != BASE_SHA:
        raise ValueError('Accepted current-main catalogue drift')
    source = json.loads(raw)
    stages = module(root, STAGES, 'chosen_completion_stages')
    source_stages = module(root, SOURCE_STAGES, 'chosen_source_completion_stages')
    refine = module(root, REFINE, 'chosen_completion_refinements')
    choices = stages.build(root)
    source_choices = source_stages.build(root)
    stages.validate_packet(choices)
    source_stages.validate_packet(source_choices)
    events, event_followup = apply_event_corrections(root, choices, pinned(root, EVENTS, EVENTS_SHA))
    definitions = canonical_definitions(root)
    source_events = pinned(root, SOURCE_EVENTS, SOURCE_EVENTS_SHA)
    aligned = {followup.QUEST: followup for followup in (threatened_dreams, rotten_blood)}
    source_events["records"] = [
        aligned[row["quest_ref"]["key"]].align_historical_associations(
            row, definitions[row["quest_ref"]["key"]]["oteryn_recipe"]["payload"]["recipe"])
        if row["quest_ref"]["key"] in aligned else row
        for row in source_events["records"]
    ]
    plan = binding_plan(
        choices,
        events,
        pinned(root, NPC, NPC_SHA),
        event_followup,
        source_choices,
        source_events,
    )
    native_paths = apply_native_talk_bindings(root, plan, definitions)
    refined, proof = refine.apply(root, source['quests'])
    base = dict(source, quests=refined)
    candidate = stages.merge(base, choices)
    candidate = source_stages.merge(candidate, source_choices)
    inputs = [BASE, STAGES, SOURCE_STAGES, TERMINAL_REFINEMENTS, REFINE, proof['path'],
              TOOL + 'samples/state-effect-refinements/effect_refinements.schema.json',
              EVENTS, event_followup['path'], SOURCE_EVENTS, NPC,
              TOOL + 'quest_completion_import.py', TOOL + 'quest_rotten_blood_followup.py', TOOL + 'quest_threatened_dreams_followup.py', TOOL + 'galthen_native_kills.py', TOOL + 'native_talk_binding_evidence.py', *native_paths]
    sources = [{'path': path, 'sha256': sha((root / path).read_bytes())} for path in inputs]
    sources += choices['authoring_sources']
    candidate['classification'] = 'LOCAL_SOURCE_AND_CHOSEN_IMPORT_CANDIDATE_NOT_ACTIVATED'
    # Original current-main provenance remains in the pinned base; include it
    # along with the local projection inputs, without claiming local Source
    # shards are identical to the newer main's four changed Source cores.
    candidate['authoring_sources'] = source['authoring_sources'] + sources
    transitions = [t for q in candidate['quests'] for t in q['transitions']]
    unsupported = sum(any(e['effect']['kind'] == 'COMPUTED' or not e['from_exact']
                          for e in t['effects']) for t in transitions)
    if unsupported != 382 or candidate['counts']['quests'] != 310:
        raise ValueError('Finite completion selection changed')
    data = encode(candidate)
    receipt = {
        'schema': 'OTERYN_QUEST_COMPLETION_IMPORT_CANDIDATE/v1',
        'accepted_source_main': MAIN,
        'accepted_source_state_sha256': BASE_SHA,
        'path': OUTPUT, 'sha256': sha(data),
        'counts': candidate['counts'],
        'unsupported_transitions': unsupported,
        'chosen_progress': choices['summary'],
        'chosen_source_progress': source_choices['summary'],
        'chosen_source_progress_holds': source_choices['held'],
        'source_effect_refinements': 5,
        'input_provenance': sources,
        'production_source_lowering_unchanged': True,
        'canonical_quest_definitions_unchanged': True,
        'runtime_activated': False,
        'native_event_dispatch_bindings': sum(stage['runtime_enabled'] for row in plan['records'] for stage in row['stages']),
        'native_NPC_dialogue_bindings': sum(stage['runtime_enabled'] for row in plan['records'] for stage in row['stages'] if stage['event_identity_associations']['kind'] == 'talk'),
        'native_reward_delivery_bindings': 0,
        'binding_plan': {'path': PLAN, 'sha256': sha(encode(plan)), 'counts': plan['counts']},
        'limits': [
            'Stage counts are explicitly chosen occurrence counters, not donor equivalence',
            'NPC/event eligibility, level/premium/prerequisite checks and rewards require owning callers',
            'Authored and chosen-source daily recipes have no cycle-reset binding',
            'Nine terminal-count recipes are normalized only in the candidate projection; canonical chosen payloads and SOURCE holds remain unchanged',
            'XP is retained as intent; the accepted JSON loader does not import experience',
            'This file is not the production embedded quest-state.json',
        ],
    }
    return {OUTPUT: data, RECEIPT: encode(receipt), PLAN: encode(plan)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    root = args.root.resolve()
    for path, raw in expected(root).items():
        target = root / path
        if args.check:
            if not target.is_file() or target.read_bytes() != raw:
                raise ValueError('Completion import drift: ' + path)
        else:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(raw)
    print('Completion import: 310 quests; 3217 tracks; 5150 transitions; 382 unsupported; 0 chosen-source holds; activation=false')


if __name__ == '__main__':
    main()

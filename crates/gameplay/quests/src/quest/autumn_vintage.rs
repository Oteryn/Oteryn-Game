//! Authored journal projection of the World-owned vintage.
use super::*;

use crate::quest::native_facts::facts;

facts! {
    "../../../../../content/quests/native-facts/autumn-vintage.json",
    pub QUEST: text,
    pub START: text,
    pub PROGRESS: text,
    pub PREFIX: text,
    INITIAL: i64,
    STARTED: i64,
    FINAL_STAGE: i64,
    JOIN: text,
    JOIN_STAGE: i64,
    DEPOSIT: text,
    DEPOSIT_STAGE: i64,
    TREAD: text,
    TREAD_STAGE: i64,
    SUGAR: text,
    SUGAR_STAGE: i64,
    WATER: text,
    WATER_STAGE: i64,
    SHIP: text,
    SHIP_STAGE: i64,
    CLAIM: text,
    CLAIM_STAGE: i64,
}

pub const ACTIONS: [(&str, i64); 7] = [
    (JOIN, JOIN_STAGE),
    (DEPOSIT, DEPOSIT_STAGE),
    (TREAD, TREAD_STAGE),
    (SUGAR, SUGAR_STAGE),
    (WATER, WATER_STAGE),
    (SHIP, SHIP_STAGE),
    (CLAIM, CLAIM_STAGE),
];

pub(super) fn transitions() -> [QuestTransition; ACTIONS.len()] {
    ACTIONS.map(|(action, stage)| QuestTransition {
        key: format!("{PREFIX}{action}"),
        quest: QUEST.into(),
        effects: vec![
            QuestEffect {
                track: START.into(),
                from: QuestComparison::Eq(STARTED),
                effect: QuestEffectKind::Set(STARTED),
            },
            QuestEffect {
                track: PROGRESS.into(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::RaiseTo(stage),
            },
        ],
        completes: stage == FINAL_STAGE,
        experience: None,
        world_change: None,
    })
}

pub(super) fn extend(mut base: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let Some(previous) = base.definition_hash(QUEST) else {
        return Ok(base);
    };
    let mut tracks: Vec<_> = base.tracks.values().cloned().collect();
    tracks.push(QuestTrack {
        key: PROGRESS.into(),
        quest: QUEST.into(),
        initial: INITIAL,
        min: INITIAL,
        max: FINAL_STAGE,
    });
    let mut transitions: Vec<_> = base.transitions.values().cloned().collect();
    transitions.extend(self::transitions());
    let mut next = QuestStateCatalogue::new(base.content_revision.clone(), tracks, transitions)
        .map_err(|error| format!("vintage journal: {error:?}"))?;
    let current = next.definition_hash(QUEST).ok_or("vintage definition")?;
    base.hashes.insert(QUEST.into(), current);
    next.hashes = base.hashes;
    next.authored_bindings = base.authored_bindings;
    next.completion_sets = base.completion_sets;
    next.npc_legacy = base.npc_legacy;
    next.native_recipe_evidence = base.native_recipe_evidence;
    next.predecessors = base.predecessors;
    next.predecessors
        .entry(QUEST.into())
        .or_default()
        .push(NpcDefinitionPredecessor {
            hash: previous,
            defaults: [(PROGRESS.into(), INITIAL)].into(),
        });
    Ok(next)
}

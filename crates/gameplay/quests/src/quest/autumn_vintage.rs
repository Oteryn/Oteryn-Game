//! Authored journal projection of the World-owned vintage.
use super::*;

pub const QUEST: &str = "oteryn:quest.authored.annual_autumn_vintage";
pub const START: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/s1";
pub const PROGRESS: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/production";
pub const PREFIX: &str = "oteryn:quest-transition/autumn-vintage/";

pub const ACTIONS: [(&str, i64); 7] = [
    ("join", 1),
    ("deposit", 2),
    ("tread", 3),
    ("sugar", 3),
    ("water", 3),
    ("ship", 4),
    ("claim", 5),
];

pub(super) fn extend(mut base: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let Some(previous) = base.definition_hash(QUEST) else {
        return Ok(base);
    };
    let mut tracks: Vec<_> = base.tracks.values().cloned().collect();
    tracks.push(QuestTrack {
        key: PROGRESS.into(),
        quest: QUEST.into(),
        initial: 0,
        min: 0,
        max: 5,
    });
    let mut transitions: Vec<_> = base.transitions.values().cloned().collect();
    transitions.extend(ACTIONS.map(|(action, stage)| QuestTransition {
        key: format!("{PREFIX}{action}"),
        quest: QUEST.into(),
        effects: vec![
            QuestEffect {
                track: START.into(),
                from: QuestComparison::Eq(1),
                effect: QuestEffectKind::Set(1),
            },
            QuestEffect {
                track: PROGRESS.into(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::RaiseTo(stage),
            },
        ],
        completes: stage == 5,
        experience: None,
        world_change: None,
    }));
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
            defaults: [(PROGRESS.into(), 0)].into(),
        });
    Ok(next)
}

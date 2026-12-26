//! Completion metadata preserves exact old NPC pins and existing absent-track semantics.
use super::{NpcRuleCatalog, admission};
use crate::quest::{
    NpcDefinitionPredecessor, QuestStateCatalogue, definition_pins, definition_predecessors,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) fn register(
    active: &mut QuestStateCatalogue,
    source: &NpcRuleCatalog,
) -> Result<(), String> {
    for quest in definition_predecessors::rules_without_completion()? {
        let mut transitions = active.transitions.clone();
        let mut changed = false;
        for program in source
            .programs()
            .iter()
            .filter(|p| p.document.quest == quest)
        {
            if !program.document.rules.iter().any(|rule| rule.completes) {
                continue;
            }
            let mut previous = program.clone();
            for rule in &mut previous.document.rules {
                rule.completes = false;
            }
            previous.digest =
                Sha256::digest(serde_json::to_vec(&previous.document).map_err(|e| e.to_string())?)
                    .into();
            let mut marker = transitions
                .remove(&admission::binding_key(program))
                .ok_or("missing current completion marker")?;
            marker.key = admission::binding_key(&previous);
            if transitions.insert(marker.key.clone(), marker).is_some() {
                return Err("duplicate completion predecessor marker".into());
            }
            changed = true;
        }
        if changed {
            let previous = QuestStateCatalogue::new(
                active.content_revision.clone(),
                active.tracks.values().cloned().collect(),
                transitions.into_values().collect(),
            )
            .map_err(|e| format!("{e:?}"))?;
            let hash = previous
                .definition_hash(quest)
                .ok_or("missing completion predecessor quest")?;
            // These NPC definitions changed only metadata: leaving missing rows
            // missing retains both Native defaults and Lua's source sentinel.
            active
                .predecessors
                .entry(quest.into())
                .or_default()
                .push(NpcDefinitionPredecessor {
                    hash,
                    defaults: BTreeMap::new(),
                });
        }
    }
    // Absent tracks retain their source defaults. The rows without a measured revision of their
    // own were measured on the complete deployed catalogue at 871c1dec7.
    for &(ref quest, hash) in &definition_pins::pins()?.npc_rules {
        if active.definition_hash(quest).is_some() {
            active
                .predecessors
                .entry(quest.clone())
                .or_default()
                .push(NpcDefinitionPredecessor {
                    hash,
                    defaults: BTreeMap::new(),
                });
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "completion_predecessors_tests.rs"]
mod tests;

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
mod tests {
    #[test]
    fn qpkg3_edron_save_accepts_only_the_deployed_pin() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let quest = "oteryn:quest.grave_danger_quest";
        let mut hash = [
            0x50, 0x54, 0x57, 0x5c, 0xd5, 0x5c, 0x76, 0x48, 0x05, 0x22, 0xbd, 0xc3, 0x1b, 0xab,
            0x71, 0x18, 0x73, 0xfc, 0x7d, 0xd8, 0x59, 0xb3, 0x83, 0x2d, 0x4b, 0xca, 0xcb, 0xee,
            0xed, 0xe0, 0x25, 0x9e,
        ];
        assert_ne!(loaded.catalogue().definition_hash(quest), Some(hash));
        assert!(
            super::super::legacy_defaults(loaded.catalogue(), quest, &hash)
                .ok_or("missing deployed Edron save pin")?
                .is_empty()
        );
        hash[0] ^= 1;
        assert!(super::super::legacy_defaults(loaded.catalogue(), quest, &hash).is_none());
        Ok(())
    }

    #[test]
    fn m04_terminal_metadata_accepts_only_exact_previous_pins() -> Result<(), String> {
        let baseline: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("fixtures/m04_pre_completion_hashes.json"))
                .map_err(|e| e.to_string())?;
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        for (quest, text) in baseline {
            let mut hash = [0u8; 32];
            for (i, byte) in hash.iter_mut().enumerate() {
                *byte =
                    u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
            }
            assert_ne!(loaded.catalogue().definition_hash(&quest), Some(hash));
            assert!(
                super::super::legacy_defaults(loaded.catalogue(), &quest, &hash)
                    .ok_or("missing exact predecessor")?
                    .is_empty()
            );
            hash[0] ^= 1;
            assert!(super::super::legacy_defaults(loaded.catalogue(), &quest, &hash).is_none());
            let source = super::super::NpcRuleCatalog::runtime().map_err(|e| e.to_string())?;
            assert_eq!(
                source
                    .program(&quest)
                    .ok_or("programme")?
                    .document
                    .rules
                    .iter()
                    .filter(|r| r.completes)
                    .count(),
                1
            );
        }
        Ok(())
    }
}

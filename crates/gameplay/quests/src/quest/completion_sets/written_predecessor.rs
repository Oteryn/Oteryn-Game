//! Restore the exact prior claim set before a separate optional written reward.
//! Mandatory claim membership and all other progress must match unchanged.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Addition {
    transition: String,
    track: String,
}

pub(super) fn retain(
    catalogue: &mut QuestStateCatalogue,
    rules: &BTreeMap<String, CompletionSet>,
) -> Result<(), String> {
    let additions: BTreeMap<String, Addition> = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authoring/written-predecessors.json"
    ))
    .map_err(|e| e.to_string())?;
    for (quest, addition) in additions {
        let Some(transition) = catalogue.transition(&addition.transition) else {
            continue;
        };
        let rule = rules
            .get(&quest)
            .ok_or("missing written reward claim set")?;
        if transition.quest != quest
            || transition.completes
            || !matches!(transition.effects.as_slice(), [only] if only.track == addition.track)
            || rule.required_progress.contains_key(&addition.track)
            || rule
                .groups
                .iter()
                .flatten()
                .any(|key| key == &addition.track)
        {
            return Err("expected independent written reward".into());
        }
        let tracks = catalogue
            .tracks
            .iter()
            .filter(|(k, t)| t.quest == quest && **k != addition.track)
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect();
        let transitions = catalogue
            .transitions
            .iter()
            .filter(|(k, t)| t.quest == quest && **k != addition.transition)
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect();
        let hash = Sha256::new()
            .chain_update(super::super::definition_hash(&quest, &tracks, &transitions))
            .chain_update(serde_json::to_vec(rule).map_err(|e| e.to_string())?)
            .finalize()
            .into();
        catalogue
            .predecessors
            .entry(quest)
            .or_default()
            .push(NpcDefinitionPredecessor {
                hash,
                defaults: BTreeMap::new(),
            });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn saved_lighthouse_before_book_still_loads() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let old = [
            117, 27, 61, 93, 201, 239, 165, 220, 235, 21, 190, 168, 155, 2, 98, 49, 237, 89, 241,
            175, 238, 138, 213, 197, 236, 39, 213, 85, 118, 220, 211, 73,
        ];
        assert!(
            crate::quest::npc_rules::legacy_defaults(
                loaded.catalogue(),
                "oteryn:quest.thais_lighthouse_quest",
                &old
            )
            .is_some()
        );
        Ok(())
    }
}

//! Earlier definitions that a saved Character may still hold, one typed row per Quest in
//! `content/quests/definition-predecessors/r4_<name>.json`. The rows only choose a compatible
//! reconstruction; they never enter a definition hash.
use super::{QuestStateCatalogue, valid_quest_key};
use crate::r4_entries::{R4_DEFINITION_PREDECESSORS, parse_rows, present};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    quest: String,
    /// What the Quest's authored binding keeps of the definition before it.
    #[serde(default, deserialize_with = "present")]
    binding: Option<BindingRoute>,
    /// The published NPC rules had no completing rule.
    #[serde(default)]
    rules_without_completion: bool,
    /// The published Quest had no death objective.
    #[serde(default, deserialize_with = "present")]
    before_death_objective: Option<BeforeDeathObjective>,
    /// What the staging definition of the Quest did not have before its binding.
    #[serde(default, deserialize_with = "present")]
    before_quest_binding: Option<BeforeQuestBinding>,
}

/// Without a route, a binding drops every earlier definition of its Quest.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum BindingRoute {
    /// NPC programs already wrote the tracks: keep every earlier definition, with the defaults
    /// that the new tracks admit.
    ExtendsNpcPrograms,
    /// The NPC programs stay, with their defaults of absent tracks.
    KeepsNpcDefaults,
    /// The definition before the binding, with its initial track values as defaults.
    ExtendsDefinition,
    /// The definition before the binding; absent tracks stay absent.
    ExtendsDefinitionWithoutDefaults,
    /// The binding was published with this stage and its track only.
    ExtendsStage(String),
}

/// What the objective added. The rest of the current definition is the published one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BeforeDeathObjective {
    pub(super) objective: String,
    pub(super) tracks: Vec<String>,
    pub(super) transitions: Vec<String>,
    /// The published Quest already had its claim set, without progress in the new tracks.
    pub(super) had_claim_set: bool,
}

/// The added track and writers. The rest of the current definition is the earlier one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BeforeQuestBinding {
    #[serde(default, deserialize_with = "present")]
    pub(super) track: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub(super) world_callback: Option<String>,
    /// Reward callbacks; their value markers are left out with them.
    #[serde(default)]
    pub(super) rewards: Vec<String>,
}

/// Rows by Quest, each with the name of its file.
type Rows<'a> = BTreeMap<String, (&'a str, Row)>;

fn parse<'a>(documents: &[(&'a str, &str)]) -> Result<Rows<'a>, String> {
    let mut rows = Rows::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        let refuse = |error: &str| Err(format!("{name}: {error} {}", row.quest));
        if !valid_quest_key(&row.quest) {
            return refuse("invalid predecessor Quest");
        }
        if row.binding.is_none()
            && !row.rules_without_completion
            && row.before_death_objective.is_none()
            && row.before_quest_binding.is_none()
        {
            return refuse("predecessor row without a form:");
        }
        if matches!(&row.binding, Some(BindingRoute::ExtendsStage(stage)) if stage.is_empty()) {
            return refuse("empty published stage of");
        }
        if let Some(before) = &row.before_death_objective {
            let keys: BTreeSet<_> = before.tracks.iter().chain(&before.transitions).collect();
            if !valid_quest_key(&before.objective)
                || before.tracks.is_empty()
                || keys.len() != before.tracks.len() + before.transitions.len()
                || !keys.into_iter().all(|key| valid_quest_key(key))
            {
                return refuse("invalid or repeated addition of");
            }
        }
        if let Some(before) = &row.before_quest_binding {
            let keys: Vec<_> = before
                .track
                .iter()
                .chain(&before.world_callback)
                .chain(&before.rewards)
                .collect();
            if keys.is_empty()
                || keys.iter().collect::<BTreeSet<_>>().len() != keys.len()
                || !keys.into_iter().all(|key| valid_quest_key(key))
            {
                return refuse("empty, invalid or repeated binding addition of");
            }
        }
        if rows.contains_key(&row.quest) {
            return refuse("duplicate predecessor Quest");
        }
        rows.insert(row.quest.clone(), (name, row));
    }
    Ok(rows)
}

fn rows() -> Result<&'static Rows<'static>, String> {
    static ROWS: OnceLock<Result<Rows<'static>, String>> = OnceLock::new();
    ROWS.get_or_init(|| parse(R4_DEFINITION_PREDECESSORS))
        .as_ref()
        .map_err(Clone::clone)
}

pub(super) fn binding(quest: &str) -> Result<Option<&'static BindingRoute>, String> {
    Ok(rows()?.get(quest).and_then(|(_, row)| row.binding.as_ref()))
}

pub(super) fn extended_without_defaults() -> Result<impl Iterator<Item = &'static str>, String> {
    Ok(rows()?.iter().filter_map(|(quest, (_, row))| {
        matches!(
            row.binding,
            Some(BindingRoute::ExtendsDefinitionWithoutDefaults)
        )
        .then_some(quest.as_str())
    }))
}

pub(super) fn rules_without_completion() -> Result<impl Iterator<Item = &'static str>, String> {
    Ok(rows()?
        .iter()
        .filter(|(_, (_, row))| row.rules_without_completion)
        .map(|(quest, _)| quest.as_str()))
}

/// File, Quest and additions.
pub(super) fn before_death_objectives()
-> Result<impl Iterator<Item = (&'static str, &'static str, &'static BeforeDeathObjective)>, String>
{
    Ok(rows()?.iter().filter_map(|(quest, (name, row))| {
        Some((*name, quest.as_str(), row.before_death_objective.as_ref()?))
    }))
}

/// Quest and binding additions.
pub(super) fn before_quest_bindings()
-> Result<impl Iterator<Item = (&'static str, &'static BeforeQuestBinding)>, String> {
    Ok(rows()?
        .iter()
        .filter_map(|(quest, (_, row))| Some((quest.as_str(), row.before_quest_binding.as_ref()?))))
}

/// Every row names a known Quest, and a binding, stage, track or transition that it has.
pub(super) fn verify(catalogue: &QuestStateCatalogue) -> Result<(), String> {
    verify_rows(rows()?, catalogue)
}

fn verify_rows(rows: &Rows<'_>, catalogue: &QuestStateCatalogue) -> Result<(), String> {
    let bound = catalogue
        .authored_bindings()
        .ok_or("predecessors without authored bindings")?;
    for (quest, (name, row)) in rows {
        if !super::authored_bindings::embedded::known_quest(catalogue, quest) {
            return Err(format!("{name}: unknown Quest {quest}"));
        }
        if let Some(route) = &row.binding {
            let binding = bound
                .quests
                .iter()
                .find(|binding| binding.quest == *quest)
                .ok_or_else(|| format!("{name}: no authored binding of {quest}"))?;
            if let BindingRoute::ExtendsStage(stage) = route
                && !binding.stages.iter().any(|bound| bound.key == *stage)
            {
                return Err(format!("{name}: unknown stage {stage} of {quest}"));
            }
        }
        if let Some(before) = &row.before_death_objective {
            for key in &before.tracks {
                if catalogue
                    .track(key)
                    .is_none_or(|track| track.quest != *quest)
                {
                    return Err(format!("{name}: unknown track {key} of {quest}"));
                }
            }
            for key in &before.transitions {
                if catalogue
                    .transition(key)
                    .is_none_or(|transition| transition.quest != *quest)
                {
                    return Err(format!("{name}: unknown transition {key} of {quest}"));
                }
            }
        }
        if let Some(before) = &row.before_quest_binding {
            if let Some(key) = &before.track
                && catalogue
                    .track(key)
                    .is_none_or(|track| track.quest != *quest)
            {
                return Err(format!("{name}: unknown track {key} of {quest}"));
            }
            for key in before.world_callback.iter().chain(&before.rewards) {
                if catalogue
                    .transition(key)
                    .is_none_or(|transition| transition.quest != *quest)
                {
                    return Err(format!("{name}: unknown transition {key} of {quest}"));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "definition_predecessors_tests.rs"]
mod tests;

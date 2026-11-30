//! Adapt the existing UTC cooking planner to the fenced source-NPC owner.
use super::*;
use oteryn_gameplay_quests::quest::{
    hot_cuisine::{HotCuisineProgram, YearMonth},
    npc_rules::NpcRuleError,
};

pub(super) fn owns(request: &NpcProgramRequest) -> bool {
    request.npc == oteryn_gameplay_quests::quest::hot_cuisine::NPC
        && request.trigger == NpcRuleTrigger::Say
        && HotCuisineProgram::embedded().is_ok_and(|p| p.is_recipe_topic(request.topic))
}

pub(super) fn optimistic() -> std::result::Result<NpcInventorySnapshot, NpcRuleError> {
    HotCuisineProgram::embedded()?.optimistic_inventory()
}

pub(super) fn keys() -> std::result::Result<Vec<String>, NpcRuleError> {
    Ok(optimistic()?
        .items
        .into_keys()
        .map(|key| key.item)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect())
}

pub(super) fn plan(
    source: &NpcRuleCatalog,
    input: &NpcRuleInput<'_>,
) -> std::result::Result<Option<NpcRulePlan>, NpcRuleError> {
    let native = HotCuisineProgram::embedded()?;
    let generic = source
        .program(oteryn_gameplay_quests::quest::hot_cuisine::QUEST)
        .ok_or_else(|| {
            NpcRuleError::MissingNativeResolution("Hot Cuisine source programme".into())
        })?;
    let calendar = native.calendar_snapshot(input, YearMonth::from_unix_seconds)?;
    if let Some(plan) = native.plan(generic, input, &calendar)? {
        return Ok(Some(plan));
    }
    // Menus/cancellation still belong to the ordinary source dialogue. A
    // denied native callback cannot fall through into an unfenced item effect.
    match source.plan_storage(input) {
        Err(NpcRuleError::MissingNativeResolution(_)) => Ok(None),
        result => result,
    }
}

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

/// Cooks have a persisted count. These daily rules can be selected anew only
/// after their fenced phase and cooldown checks admit another attempt.
pub(in crate::durability) fn claim_key(
    plan: &NpcRulePlan,
    command: CommandRef,
) -> std::result::Result<String, DurabilityError> {
    let rule = plan
        .selected_rule_keys
        .first()
        .ok_or(DurabilityError::InvalidStoredState)?;
    let mut input = rule.clone();
    if plan.quest == oteryn_gameplay_quests::quest::hot_cuisine::QUEST
        && let Some(index) = rule.strip_prefix(CLAIM_RULES.cook_prefix)
    {
        let index: u8 = index
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if !(1..=CLAIM_RULES.recipes).contains(&index) {
            return Err(DurabilityError::InvalidStoredState);
        }
        let key = format!(
            "{}{}",
            CLAIM_RULES.cook_track_prefix,
            index
                .checked_add(1)
                .ok_or(DurabilityError::InvalidStoredState)?
        );
        let changes: Vec<_> = plan
            .track_changes
            .iter()
            .filter(|change| change.key == key)
            .collect();
        let [change] = changes.as_slice() else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if change.before < 0 || change.before.checked_add(1) != Some(change.after) {
            return Err(DurabilityError::InvalidStoredState);
        }
        input.push_str(&format!("/{}", change.after));
    } else if plan.quest == CLAIM_RULES.oramond && CLAIM_RULES.tools.contains(&rule.as_str()) {
        // Doubleday's tool handouts use a persisted equipment epoch.
        let key = CLAIM_RULES.epoch;
        let mut changes = plan.track_changes.iter().filter(|change| change.key == key);
        let change = changes.next().ok_or(DurabilityError::InvalidStoredState)?;
        if changes.next().is_some()
            || change.before < 0
            || change.before.checked_add(1) != Some(change.after)
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        input.push_str(&format!("/{}", change.after));
    }
    let mut claim = Sha256::new().chain_update(input.as_bytes());
    if CLAIM_RULES.daily.contains(&rule.as_str()) {
        // The source receipt and MINT reservation share this exact command.
        // Other programmes retain their published once-only claim keys.
        claim.update(b"/daily/");
        claim.update(command.game_session_id().as_bytes());
        claim.update(command.command_id().get().to_be_bytes());
    }
    let hash = claim
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok(format!("oteryn:reward-claim.npc-program.{hash}"))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::durability) struct ClaimRules {
    pub(in crate::durability) cook_prefix: &'static str,
    cook_track_prefix: &'static str,
    recipes: u8,
    oramond: &'static str,
    tools: [&'static str; 2],
    epoch: &'static str,
    daily: [&'static str; 13],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(in crate::durability) static CLAIM_RULES: std::sync::LazyLock<ClaimRules> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../../content/quests/npc-claim-rules.json"
        ))
        .expect("invalid quests/npc-claim-rules.json")
    });

#[test]
fn loads_claim_rules() {
    assert!(
        (1..u8::MAX).contains(&CLAIM_RULES.recipes)
            && CLAIM_RULES
                .daily
                .iter()
                .all(|key| key.starts_with("oteryn:quest-npc/"))
    );
}

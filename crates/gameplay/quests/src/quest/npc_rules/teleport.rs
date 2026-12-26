//! Bounded source NPC teleport planning; destination admission remains with the map owner.
use super::{
    NpcRuleCatalog, NpcRuleEffect, NpcRuleError, NpcRuleInput, NpcRulePlan, NpcRulePosition,
};
use crate::quest::rule_bindings::NPC_RULES;

pub const ANNUAL_AUTUMN_VINTAGE: &str = NPC_RULES.annual_autumn_vintage;
pub const EMILIE: &str = NPC_RULES.emilie;
pub const WINTERBERRY_BUNCH: &str = NPC_RULES.winterberry_bunch;
const EMILIE_NEEDS_BERRIES: &str = NPC_RULES.emilie_needs_berries;

/// A complete source branch plus its single destination and projected effects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcTeleportPlan {
    pub source: NpcRulePlan,
    pub destination: NpcRulePosition,
    pub magic: Vec<String>,
}

impl NpcRuleCatalog {
    /// Preview a teleport using storage and any explicitly admitted custody guards.
    pub fn plan_storage_teleport(
        &self,
        input: &NpcRuleInput<'_>,
    ) -> Result<Option<NpcTeleportPlan>, NpcRuleError> {
        let Some(source) = super::evaluate::plan_teleport(self, input)? else {
            return Ok(None);
        };
        let mut destination = None;
        let mut magic = Vec::new();
        for effect in &source.effects {
            match effect {
                NpcRuleEffect::Teleport { position } => {
                    if destination.replace(*position).is_some() {
                        return Err(NpcRuleError::Invalid(
                            "multiple NPC teleport destinations".into(),
                        ));
                    }
                }
                NpcRuleEffect::MagicEffect { effect } if effect == "CONST_ME_TELEPORT" => {
                    magic.push(effect.clone());
                    if magic.len() > 8 {
                        return Err(NpcRuleError::LimitExceeded);
                    }
                }
                NpcRuleEffect::Set { .. }
                | NpcRuleEffect::Add { .. }
                | NpcRuleEffect::SetNowPlus { .. }
                | NpcRuleEffect::SetTopic { .. }
                | NpcRuleEffect::EndConversation { .. } => {}
                _ => {
                    return Err(NpcRuleError::MissingNativeResolution(
                        "NPC teleport effect".into(),
                    ));
                }
            }
        }
        Ok(destination.map(|destination| NpcTeleportPlan {
            source,
            destination,
            magic,
        }))
    }

    /// Prove Emilie's refusal with the same fenced count used by the passage.
    pub fn plan_winterberry_refusal(
        &self,
        input: &NpcRuleInput<'_>,
    ) -> Result<Option<NpcRulePlan>, NpcRuleError> {
        if input.npc != EMILIE {
            return Ok(None);
        }
        Ok(super::evaluate::plan_teleport(self, input)?.filter(|plan| {
            plan.quest == ANNUAL_AUTUMN_VINTAGE
                && plan.selected_rule_keys == [EMILIE_NEEDS_BERRIES]
                && plan.track_changes.is_empty()
                && !plan.completes
                && matches!(
                    plan.effects.as_slice(),
                    [NpcRuleEffect::SetTopic { value: 0 }]
                )
        }))
    }
}

#[cfg(test)]
mod tests;

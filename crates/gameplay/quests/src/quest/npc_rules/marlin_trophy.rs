//! Only Pemaret's fixed fish exchange has this inventory-owned planner.
use super::*;

impl NpcRuleCatalog {
    /// The transaction supplies locked fish counts; other native guards stay refused.
    pub fn plan_marlin_items(
        &self,
        input: &NpcRuleInput<'_>,
    ) -> Result<Option<NpcRulePlan>, NpcRuleError> {
        if input.npc != "oteryn:npc.pemaret" {
            return Err(NpcRuleError::Invalid("not Pemaret".into()));
        }
        if self
            .program("oteryn:quest.marlin_trophy_quest")
            .is_none_or(|program| {
                program
                    .document
                    .rules
                    .iter()
                    .flat_map(|rule| &rule.guards)
                    .any(|guard| {
                        !matches!(
                            guard,
                            NpcRuleGuard::Storage { .. } | NpcRuleGuard::Item { .. }
                        )
                    })
            })
        {
            return Err(NpcRuleError::MissingNativeResolution(
                "Pemaret guard".into(),
            ));
        }
        let plan = evaluate::plan(self, input, &BTreeMap::new(), false)?;
        if plan.as_ref().is_some_and(|plan| {
            plan.quest != "oteryn:quest.marlin_trophy_quest"
                || plan.effects.iter().any(|effect| {
                    !matches!(
                        effect,
                        NpcRuleEffect::Set { .. }
                            | NpcRuleEffect::SetTopic { .. }
                            | NpcRuleEffect::TakeItem { .. }
                            | NpcRuleEffect::GiveItem { .. }
                    )
                })
        }) {
            return Err(NpcRuleError::MissingNativeResolution(
                "Pemaret effect".into(),
            ));
        }
        Ok(plan)
    }
}

#[cfg(test)]
#[path = "marlin_trophy_tests.rs"]
mod tests;

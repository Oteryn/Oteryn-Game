//! Read-only equipment admission composed with the existing source storage receipt.
use super::*;

impl NpcRuleCatalog {
    /// Closed equipment-and-storage branches; item mutation remains on its owner.
    pub fn equipped_storage_requirements(&self, npc: &str) -> Option<BTreeMap<String, String>> {
        let mut required = BTreeMap::new();
        for rule in self
            .programs
            .iter()
            .flat_map(|p| &p.document.rules)
            .filter(|r| r.npc == npc)
        {
            for guard in &rule.guards {
                match guard {
                    NpcRuleGuard::Storage { .. }
                    | NpcRuleGuard::StorageTime { .. }
                    | NpcRuleGuard::CalendarMonth { .. }
                    | NpcRuleGuard::Level { .. }
                    | NpcRuleGuard::Vocation { .. }
                    | NpcRuleGuard::Premium { .. } => {}
                    NpcRuleGuard::Equipped { slot, item }
                        if matches!(slot.as_str(), "head" | "necklace") =>
                    {
                        if required
                            .insert(slot.clone(), item.clone())
                            .is_some_and(|old| old != *item)
                        {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
            if rule.effects.iter().any(|effect| {
                !matches!(
                    effect,
                    NpcRuleEffect::Set { .. }
                        | NpcRuleEffect::Add { .. }
                        | NpcRuleEffect::SetNowPlus { .. }
                        | NpcRuleEffect::SetTopic { .. }
                        | NpcRuleEffect::EndConversation { .. }
                        | NpcRuleEffect::Experience { .. }
                )
            }) {
                return None;
            }
        }
        (!required.is_empty()).then_some(required)
    }

    pub fn optimistic_equipped_inventory(&self, npc: &str) -> Option<NpcInventorySnapshot> {
        Some(NpcInventorySnapshot {
            equipped: self.equipped_storage_requirements(npc)?,
            ..NpcInventorySnapshot::default()
        })
    }

    /// Evaluate only with an equipment-owner snapshot; this method never applies effects.
    pub fn plan_equipped_storage(
        &self,
        input: &NpcRuleInput<'_>,
    ) -> Result<Option<NpcRulePlan>, NpcRuleError> {
        self.equipped_storage_requirements(input.npc)
            .ok_or_else(|| NpcRuleError::MissingNativeResolution("equipped storage".into()))?;
        evaluate::plan(self, input, &BTreeMap::new(), false)
    }
}

#[cfg(test)]
#[path = "equipped_storage_tests.rs"]
mod tests;

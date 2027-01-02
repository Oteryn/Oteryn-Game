//! Read-only equipment admission composed with the existing source storage receipt.
use super::*;

/// The slots that the durable equipment snapshot names.
fn snapshot_slot(slot: &str) -> bool {
    matches!(slot, "head" | "armor" | "legs" | "feet" | "necklace")
}

impl NpcRuleCatalog {
    /// The worn items that the rules of `npc` name, each in its slot; empty when no rule looks at
    /// the equipment. `None` when a rule names a slot outside the snapshot, or two rules want
    /// different items in one slot.
    pub fn equipped_requirements(&self, npc: &str) -> Option<BTreeMap<String, String>> {
        let mut required = BTreeMap::new();
        for guard in self
            .programs
            .iter()
            .flat_map(|p| &p.document.rules)
            .filter(|rule| rule.npc == npc)
            .flat_map(|rule| &rule.guards)
        {
            if let NpcRuleGuard::Equipped { slot, item } = guard
                && (!snapshot_slot(slot)
                    || required
                        .insert(slot.clone(), item.clone())
                        .is_some_and(|old| old != *item))
            {
                return None;
            }
        }
        Some(required)
    }

    /// Closed equipment-and-storage branches; item mutation remains on its owner.
    pub fn equipped_storage_requirements(&self, npc: &str) -> Option<BTreeMap<String, String>> {
        let required = self.equipped_requirements(npc)?;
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
                    | NpcRuleGuard::Premium { .. }
                    | NpcRuleGuard::Equipped { .. } => {}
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

//! Shared boss cooldown query, composed with the admitted Character and native durability.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_encounter::apply_slot_loot_bonus;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_encounter::slot_bonus_rolls;
#[path = "boss_encounter/catalogue.rs"]
mod catalogue;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn boss_cooldowns_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> super::guild_intent::GuildReply {
        self.quests()
            .boss_cooldowns_wire(admitted, id, kind, payload)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn boss_cooldowns_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn boss_cooldowns_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> crate::gameplay_transport::guild_intent::GuildReply {
            self.boss_cooldowns_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod slot_loot_tests {
    use super::slot_bonus_rolls;

    #[test]
    fn donor_percentage_is_an_exact_per_recipient_extra_roll_multiplier() {
        let death = [9; 16];
        // These recipients straddle the deterministic 25% draw boundary, proving that one
        // personal boss death does not share a single bonus roll among all reward chests.
        assert_eq!(slot_bonus_rolls(25, death, &[6; 16]), 1);
        assert_eq!(slot_bonus_rolls(25, death, &[1; 16]), 0);
        assert_eq!(slot_bonus_rolls(100, death, &[2; 16]), 1);
        assert_eq!(slot_bonus_rolls(250, death, &[2; 16]), 2);
        assert_eq!(slot_bonus_rolls(300, death, &[2; 16]), 3);
    }

    #[test]
    fn a_slot_bonus_plan_above_forty_eight_corpse_entries_is_refused_whole()
    -> Result<(), &'static str> {
        use crate::combat::{
            CombatResourceLimitError, GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX,
            check_corpse_container_capacity,
        };
        use oteryn_gameplay_items::loot_plan::{
            LootDefinitionRef, LootPlanDeathKey, LootSelectionAlgorithm, LootTableDefinition,
            LootTableEntry, plan_creature_loot,
        };
        // Mirrors settle_loot: the direct corpse entries of the whole plan are checked
        // before any MINT. 48 certain equipment drops fill a corpse exactly.
        let reference = LootDefinitionRef::new("Loot", "oteryn:loot.boss", "definition-r1");
        let mut table = LootTableDefinition {
            algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
            entries: (0..GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX)
                .map(|n| LootTableEntry {
                    item: LootDefinitionRef::new(
                        "Item",
                        format!("oteryn:item.equipment{n}"),
                        "definition-r1",
                    ),
                    min_count: 1,
                    max_count: 1,
                    probability_ppm: Some(1_000_000),
                    details: Default::default(),
                })
                .collect(),
        };
        let death = [9; 16];
        let direct = |table: &LootTableDefinition| {
            plan_creature_loot(
                LootPlanDeathKey::new([1; 16], [2; 16], 1, 1, 1),
                &reference,
                table,
            )
            .map(|plan| {
                plan.entries
                    .iter()
                    .filter(|entry| entry.parent.is_none())
                    .count()
            })
        };
        assert_eq!(direct(&table), Ok(48));
        assert_eq!(check_corpse_container_capacity(48), Ok(()));
        // The bosstiary bonus rolls every equipment entry again: 96 entries, refused whole.
        super::apply_slot_loot_bonus(&mut table, 100, death, |_| true);
        let entries = direct(&table).map_err(|_| "bounded plan")?;
        assert!(
            entries > GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX,
            "{entries}"
        );
        assert_eq!(
            check_corpse_container_capacity(entries),
            Err(CombatResourceLimitError::CorpseContainerEntriesExceeded)
        );
        Ok(())
    }
}

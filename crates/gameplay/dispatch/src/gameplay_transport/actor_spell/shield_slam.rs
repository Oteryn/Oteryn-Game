//! Shield Slam weakens one auto-attack from each actor the spell actually hits.
#[cfg(test)]
#[allow(unused_imports)]
use super::ChannelSpellStates;
#[cfg(test)]
#[allow(unused_imports)]
use crate::spell::combat_batch::{CombatBatchReceipt, OwnerCombatBatch};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_spell_rules::native_actor_states::NextAutoAttackEffect;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::foundation::{CommandId, CommandRef};
    use crate::spell::combat_batch::{
        EffectReceipt, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
    };
    use oteryn_gameplay_domain::domain::charm_data::OwnerDamageResult;
    use oteryn_simulation_determinism::SemanticTimeMicros;

    #[test]
    fn shield_slam_arms_only_matching_primary_receipts() -> Result<(), Box<dyn std::error::Error>> {
        let (runtime, actors, attributes) =
            crate::spell_magnitude_owner_tests::native_weapon_damage_fixture(None);
        let primary = &actors[1];
        let splash = &actors[2];
        let command = CommandRef::new(
            attributes.binding.session,
            CommandId::new(1).map_err(|e| format!("{e:?}"))?,
        );
        let now = SemanticTimeMicros::from_micros(100_000);
        let mut batch = OwnerCombatBatch {
            caster: actors[0].actor,
            attacker: attributes.binding.character,
            current_lease_generation: attributes.binding.lease_generation,
            command,
            occurrence: SpellOccurrenceBinding {
                id: "shield-slam".into(),
                revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"]
                    .map(str::to_owned),
            },
            binding: Vec::new(),
            anchor: None,
            now_us: Some(now),
            now_ms: 100,
            effects: vec![OwnerCombatEffect {
                target: primary.actor,
                sub_ordinal: 1,
                change: OwnerCombatChange::Damage {
                    target_atom: primary.target_atom.clone(),
                    magnitude: 20,
                },
            }],
            deferred: None,
        };
        let effect = NextAutoAttackEffect {
            duration_ms: 4000,
            reduction_percent: 50,
            wheel_bonus_percent: 0,
            affects_players: false,
            refresh_existing: true,
        };
        let mut receipt = CombatBatchReceipt {
            applied: true,
            caster: batch.caster,
            command,
            effects: vec![
                EffectReceipt {
                    target: primary.actor,
                    sub_ordinal: 1,
                    health: Some(OwnerDamageResult {
                        applied: true,
                        health_before: 20,
                        health_after: 0,
                    }),
                },
                EffectReceipt {
                    target: splash.actor,
                    sub_ordinal: 1024,
                    health: Some(OwnerDamageResult {
                        applied: true,
                        health_before: 20,
                        health_after: 15,
                    }),
                },
            ],
        };
        let mut states = ChannelSpellStates::default();
        states.arm_shield_slam(&runtime, &batch, &receipt, effect);
        assert!(
            states.shield_slam_debuff(splash.actor, now.get()).is_none(),
            "Carnage splash"
        );
        batch.effects[0].target = splash.actor;
        states.arm_shield_slam(&runtime, &batch, &receipt, effect);
        assert!(
            states.shield_slam_debuff(splash.actor, now.get()).is_none(),
            "same target, different ordinal"
        );
        batch.effects[0].target = primary.actor;
        receipt.effects[0].health = Some(OwnerDamageResult {
            applied: true,
            health_before: 20,
            health_after: 15,
        });
        states.arm_shield_slam(&runtime, &batch, &receipt, effect);
        assert!(
            states
                .shield_slam_debuff(primary.actor, now.get())
                .is_some(),
            "surviving primary"
        );
        Ok(())
    }
}

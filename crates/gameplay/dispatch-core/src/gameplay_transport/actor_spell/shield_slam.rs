//! Core part of `gameplay_transport::actor_spell::shield_slam`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelRuntimeV1;
use super::ChannelSpellStates;
use super::ExactActorRef;
use crate::spell::combat_batch::CombatBatchReceipt;
use crate::spell::combat_batch::OwnerCombatBatch;
use oteryn_gameplay_spell_rules::native_actor_states::NextAutoAttackEffect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShieldSlamDebuff {
    cast_at_us: u64,
    until_us: u64,
    percent: u8,
}

impl ShieldSlamDebuff {
    pub fn reduce(self, damage: u32) -> u32 {
        (u64::from(damage) * u64::from(100 - self.percent) / 100) as u32
    }
}

impl ChannelSpellStates {
    pub fn arm_shield_slam(
        &mut self,
        runtime: &ChannelRuntimeV1,
        batch: &OwnerCombatBatch,
        receipt: &CombatBatchReceipt,
        effect: NextAutoAttackEffect,
    ) {
        let Some(now) = batch.now_us.map(|now| now.get()) else {
            return;
        };
        self.shield_slam.retain(|(_, debuff)| debuff.until_us > now);
        let percent = (effect.reduction_percent + effect.wheel_bonus_percent).clamp(0, 100) as u8;
        let debuff = ShieldSlamDebuff {
            cast_at_us: now,
            until_us: now.saturating_add(effect.duration_ms.saturating_mul(1_000)),
            percent,
        };
        for hit in &receipt.effects {
            if !batch.effects.iter().any(|primary| {
                primary.target == hit.target && primary.sub_ordinal == hit.sub_ordinal
            }) || !hit.health.is_some_and(|health| {
                health.health_after > 0 && health.committed_health_loss().is_some()
            }) || !runtime.contains_live_creature(hit.target)
            {
                continue;
            }
            if let Some((_, current)) = self
                .shield_slam
                .iter_mut()
                .find(|(target, _)| *target == hit.target)
            {
                if effect.refresh_existing {
                    *current = debuff;
                }
            } else {
                self.shield_slam.push((hit.target, debuff));
            }
        }
    }

    pub fn shield_slam_debuff(
        &self,
        actor: ExactActorRef,
        now_us: u64,
    ) -> Option<ShieldSlamDebuff> {
        self.shield_slam.iter().find_map(|(target, effect)| {
            (*target == actor && effect.cast_at_us <= now_us && now_us < effect.until_us)
                .then_some(*effect)
        })
    }

    pub(in crate::gameplay_transport) fn consume_shield_slam(
        &mut self,
        actor: ExactActorRef,
        effect: ShieldSlamDebuff,
    ) {
        self.shield_slam.retain(|entry| *entry != (actor, effect));
    }
}

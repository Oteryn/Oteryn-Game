//! Forge Momentum advances the live spell owner's deadlines on its periodic turn.
use super::ChannelSpellStates;
use crate::content::NativeEntryMovementCells;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::attack::ChannelAttackStates;
use crate::gameplay_transport::combat_lock_fact::{CombatLockFact, PvpLockSource};
use crate::spell::SpellBook;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};

const PERIOD_MICROS: u64 = 2_000_000;
const REDUCTION_MICROS: u64 = 2_000_000;
const BASIS_POINTS: i128 = 10_000;

impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn tick_momentum(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        attack: &ChannelAttackStates,
        book: &SpellBook,
        (actor, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
    ) -> Option<()> {
        let window = now.get() / PERIOD_MICROS;
        let key = actor.placement_identity();
        // Crystal player.cpp:10424-10458. One attempt in each even second.
        if now.get() % PERIOD_MICROS >= PERIOD_MICROS / 2
            || self
                .momentum_windows
                .get(&key)
                .is_some_and(|(held_actor, held_session, last)| {
                    *held_actor == actor && *held_session == session && *last >= window
                })
            || !self.spell_idle(runtime, actor, session)
            || runtime.owner_fence().is_err()
            || runtime
                .player_control_facts(actor, session)
                .ok()?
                .control_loss
                .is_some()
        {
            return None;
        }
        let state = self.get(runtime, actor, session)?;
        let offence = state.equipped_offence();
        if offence.helmet_tier == 0 {
            return None;
        }
        let combat = CombatLockFact::read(self, attack, actor, session, now);
        if (combat.pve_in_fight_until.is_none() && combat.pvp != PvpLockSource::LiveBlocked)
            || super::qualified_protection_zone(runtime, cells, actor) != Some(false)
        {
            return None;
        }
        let helmet = i128::from(offence.helmet_tier);
        let boots = i128::from(offence.boots_tier);
        // Crystal item.cpp:206-239 and config.lua.dist:223-234. Keep fractional
        // basis points through amplification and the additive Wheel bonus.
        let base = 5 * helmet * helmet + 190 * helmet + 5;
        let amplification = if boots == 0 {
            0
        } else {
            40 * boots * boots + 170 * boots + 40
        };
        let wheel = state.wheel_effects_at(now.get()).map_or(0, |effects| {
            effects.gem_value_milli("momentum_chance", "").max(0)
        });
        let chance =
            base * (BASIS_POINTS + amplification) + i128::from(wheel) * (BASIS_POINTS / 10);
        let draw = deterministic_decision_u64(
            &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
            DecisionOccurrenceId::from_bytes(*session.as_bytes()),
            "forge.momentum",
            window,
        )
        .ok()?;
        self.momentum_windows.insert(key, (actor, session, window));
        if i128::from(draw) % (BASIS_POINTS + 1) * BASIS_POINTS >= chance {
            return None;
        }

        let state = self.get(runtime, actor, session)?;
        let mut next = state.clone();
        let shorten = |deadline: &mut SemanticTimeMicros| {
            if *deadline > now {
                *deadline = SemanticTimeMicros::from_micros(
                    deadline
                        .get()
                        .saturating_sub(REDUCTION_MICROS)
                        .max(now.get()),
                );
            }
        };
        next.cooldowns.spells.values_mut().for_each(shorten);
        for (key, deadline) in &mut next.cooldowns.groups {
            let matching = |group: &crate::content::spell_data::CooldownGroup| group.key == *key;
            // The catalogue orders primary first and secondary second. A key
            // shared with a primary group must retain its primary deadline.
            if *deadline > now
                && book
                    .spells
                    .iter()
                    .any(|spell| spell.groups.get(1).is_some_and(matching))
                && !book
                    .spells
                    .iter()
                    .any(|spell| spell.groups.first().is_some_and(matching))
            {
                shorten(deadline);
            }
        }
        if next.cooldowns == state.cooldowns {
            return None;
        }
        next.advance_batch_revision().ok()?;
        self.commit(runtime, actor, session, next).then_some(())
    }
}

use super::{ChannelAttackStates, ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_domain::domain::uniform_draw::uniform_draw;
use oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};
use std::{collections::BTreeSet, sync::LazyLock, time::Duration};

// TibiaWiki Momentum: battle-sign trials and cooldown reductions both use two seconds.
const INTERVAL_US: u64 = Duration::from_secs(2).as_micros() as u64;
// The Wheel collector uses thousandths of a percentage point.
const CERTAIN_CHANCE_MILLI: i64 = 100 * 1_000;

pub(in crate::gameplay_transport) fn seeded_roll(
    root: &GameplayDecisionRoot,
    actor: ExactActorRef,
    tick: u64,
) -> Option<i64> {
    let entropy = deterministic_decision_u64(
        root,
        DecisionOccurrenceId::from_bytes(actor.placement_identity()),
        "wheel.momentum",
        tick,
    )
    .ok()?;
    Some(uniform_draw(entropy, 0, CERTAIN_CHANCE_MILLI - 1))
}

/// Total and Wheel contribution in ppm. Crystal player.cpp:10425-10441 scales only the helmet.
pub(super) fn momentum_ppm(
    offence: &EquippedOffence,
    wheel: Option<&WheelRuntimeEffects>,
) -> (i64, i64) {
    if offence.helmet_tier == 0 {
        return (0, 0);
    }
    let tier = i64::from(offence.helmet_tier.min(10));
    let base = (5 * tier * tier + 190 * tier + 5) * 100;
    // Round up to preserve a strict comparison against the integer roll.
    let amplified =
        (base * (1_000_000 + amplification_ppm(offence.boots_tier)) + 999_999) / 1_000_000;
    let wheel = wheel.map_or(0, |effects| effects.gem_value_milli("momentum_chance", ""));
    let wheel = wheel.max(0).saturating_mul(10);
    (amplified.saturating_add(wheel), wheel)
}

pub(super) fn amplification_ppm(boots_tier: u8) -> i64 {
    if boots_tier == 0 {
        return 0;
    }
    let tier = i64::from(boots_tier.min(10));
    (40 * tier * tier + 170 * tier + 40) * 100
}

impl ChannelAttackStates {
    pub(in crate::gameplay_transport) fn tick_momentum(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (actor, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
        outside_protection_zone: bool,
        roll: impl FnOnce(u64) -> Option<i64>,
    ) {
        let in_fight = self.in_fight_until(actor, session, now).is_some()
            || super::super::pvp_live::logout_blocked(states, actor, session, now);
        if !outside_protection_zone || !in_fight || states.is_dead(actor) {
            if let Some(index) = self.index(actor, session) {
                self.entries[index].momentum_tick_us = None;
            }
            return;
        }
        if runtime.owner_fence().is_err()
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return;
        }
        if !states.spell_idle(runtime, actor, session) {
            return;
        }
        let Some(state) = states.get_mut(runtime, actor, session) else {
            return;
        };
        let (chance, _) =
            momentum_ppm(&state.equipped_offence(), state.wheel_effects_at(now.get()));
        if chance <= 0 {
            return;
        }
        let Some(entry) = self.entry(runtime, actor, session) else {
            return;
        };
        let last = entry.momentum_tick_us.get_or_insert(now.get());
        let elapsed = now.get().saturating_sub(*last);
        if elapsed < INTERVAL_US {
            return;
        }
        // Keep the actor's cadence through delayed polls and consume only the latest due trial.
        *last = now.get() - elapsed % INTERVAL_US;
        if !roll(*last).is_some_and(|value| value * 10 < chance) {
            return;
        }

        let before = state.cooldowns.clone();
        for deadline in state.cooldowns.spells.values_mut() {
            shorten(deadline, now);
        }
        for (key, deadline) in &mut state.cooldowns.groups {
            if SECONDARY_GROUPS.contains(key) {
                shorten(deadline, now);
            }
        }
        if let Some(state) = states.get(runtime, actor, session) {
            states.record_cooldown_changes(
                runtime,
                actor,
                session,
                &before,
                &state.cooldowns,
                None,
            );
        }
    }
}

fn shorten(deadline: &mut SemanticTimeMicros, now: SemanticTimeMicros) {
    if *deadline > now {
        *deadline = SemanticTimeMicros::from_micros(
            deadline.get().saturating_sub(INTERVAL_US).max(now.get()),
        );
    }
}

static SECONDARY_GROUPS: LazyLock<BTreeSet<String>> = LazyLock::new(|| {
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../tools/content-schema/spell-authoring/cooldown-groups.json"
    ))
    .unwrap_or_default();
    catalogue["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            row["roles"]
                .as_array()
                .is_some_and(|roles| roles.iter().any(|role| role == "secondary"))
        })
        .filter_map(|row| row["key"].as_str().map(str::to_owned))
        .collect()
});

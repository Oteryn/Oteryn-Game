use super::{ChannelAttackStates, ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_domain::domain::uniform_draw::uniform_draw;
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

impl ChannelAttackStates {
    pub(in crate::gameplay_transport) fn tick_momentum(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (actor, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
        in_fight: bool,
        roll: impl FnOnce(u64) -> Option<i64>,
    ) {
        if !in_fight || states.is_dead(actor) {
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
        // The spell owner refuses writes while this actor has a reserved spell successor.
        let Some(state) = states.get_mut(runtime, actor, session) else {
            return;
        };
        let chance = state
            .wheel_effects_at(now.get())
            .map_or(0, |effects| effects.gem_value_milli("momentum_chance", ""));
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
        if !roll(*last).is_some_and(|value| value < chance) {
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

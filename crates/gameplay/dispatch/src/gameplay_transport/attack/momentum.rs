use super::{ChannelAttackStates, ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_attack::momentum::momentum_ppm;
pub use oteryn_gameplay_dispatch_attack::momentum::{amplification_ppm, seeded_roll};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::{collections::BTreeSet, sync::LazyLock, time::Duration};

// TibiaWiki Momentum: battle-sign trials and cooldown reductions both use two seconds.
const INTERVAL_US: u64 = Duration::from_secs(2).as_micros() as u64;
impl ChannelAttackStates {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn tick_momentum(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        who: (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
        outside_protection_zone: bool,
        roll: impl FnOnce(u64) -> Option<i64>,
    ) {
        if let Some(trial) =
            self.prepare_momentum(runtime, states, who, now, outside_protection_zone, roll)
        {
            self.commit_momentum(runtime, states, who, now, trial);
        }
    }

    /// Keep the attack cadence locally. Only a winning trial that can shorten a
    /// live cooldown needs the spell writer lane.
    pub(in crate::gameplay_transport) fn prepare_momentum(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        (actor, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
        outside_protection_zone: bool,
        roll: impl FnOnce(u64) -> Option<i64>,
    ) -> Option<u64> {
        let in_fight = self.in_fight_until(actor, session, now).is_some()
            || super::super::pvp_live::logout_blocked(states, actor, session, now);
        if !outside_protection_zone || !in_fight || states.is_dead(actor) {
            if let Some(index) = self.index(actor, session) {
                self.entries[index].momentum_tick_us = None;
            }
            return None;
        }
        if runtime.owner_fence().is_err()
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || !states.spell_idle(runtime, actor, session)
        {
            return None;
        }
        let state = states.get(runtime, actor, session)?;
        let (chance, _) =
            momentum_ppm(&state.equipped_offence(), state.wheel_effects_at(now.get()));
        if chance <= 0 {
            return None;
        }
        let entry = self.entry(runtime, actor, session)?;
        let last = entry.momentum_tick_us.get_or_insert(now.get());
        let elapsed = now.get().saturating_sub(*last);
        if elapsed < INTERVAL_US {
            return None;
        }
        // Keep the actor's cadence through delayed polls and consume only the latest due trial.
        let trial = now.get() - elapsed % INTERVAL_US;
        let can_shorten = state
            .cooldowns
            .spells
            .values()
            .any(|deadline| *deadline > now)
            || state
                .cooldowns
                .groups
                .iter()
                .any(|(key, deadline)| *deadline > now && SECONDARY_GROUPS.contains(key));
        if roll(trial).is_some_and(|value| value * 10 < chance) && can_shorten {
            return Some(trial);
        }
        *last = trial;
        None
    }

    /// Consume a trial freshly prepared under the same runtime and state guards.
    pub(in crate::gameplay_transport) fn commit_momentum(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (actor, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
        trial: u64,
    ) {
        let Some(entry) = self.entry(runtime, actor, session) else {
            return;
        };
        let Some(state) = states.get_mut(runtime, actor, session) else {
            return;
        };
        entry.momentum_tick_us = Some(trial);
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

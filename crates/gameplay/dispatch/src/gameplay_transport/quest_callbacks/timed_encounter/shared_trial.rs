//! Shared machine windows and wave runs serviced by the quest encounter owner.
use super::*;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use world_callbacks::SharedTrial;

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::{Owner, Player, Run, after_ms};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::Group;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(
        clippy::too_many_arguments,
        reason = "native callback supplies the live actor, placement and session"
    )]
    pub(in crate::gameplay_transport::quest_callbacks) fn shared_trial_gate(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        player: Player,
        key: u64,
        effect: &SharedTrial,
        expected: MovementPositionSnapshot,
    ) -> Option<UseDisposition> {
        let rejected = Some(UseDisposition::Rejected);
        let Ok(mut registry) = self.states.quest_callbacks.shared_trials.lock() else {
            return rejected;
        };
        if runtime.owner_fence().is_err() || runtime.read_actor_position(player.0) != Ok(expected) {
            return rejected;
        }
        registry.rebind(runtime, Owner::current(runtime, map));
        let now = self.owner_now().get();
        if let SharedTrial::Exit { group } = effect {
            return if registry
                .groups
                .get(group)
                .and_then(|group| group.run.as_ref())
                .is_some_and(|run| {
                    run.victory && now < run.due && run.participants.contains(&player)
                }) {
                None
            } else {
                rejected
            };
        }
        if registry.groups.len() >= MAX_TIMED_ENCOUNTERS
            && !registry.groups.contains_key(effect.group())
        {
            return Some(UseDisposition::Exhausted);
        }
        let group = registry
            .groups
            .entry(effect.group().to_owned())
            .or_default();
        match effect {
            SharedTrial::Machine { active_ms, .. } => {
                if !group.power(key, now, after_ms(now, *active_ms)) {
                    return Some(UseDisposition::Occupied);
                }
                if let Some((at, _)) = crate::map::view::placement_of(key) {
                    map.facts.emit_movement_effect(at, 11);
                }
                self.states
                    .chat
                    .push_quest_feedback(player.1, "The machine is working.");
            }
            SharedTrial::Entry { trial, .. } => {
                let ready = group.run.as_ref().map_or_else(
                    || group.ready(trial.quorum, now),
                    |run| run.can_join(player, now),
                );
                let native = self
                    .active_generation
                    .and_then(|active| active.native_gameplay());
                if !ready
                    || native
                        .is_none_or(|native| native.install_companion_policies(runtime).is_err())
                    || trial
                        .waves
                        .iter()
                        .flat_map(|wave| &wave.monsters)
                        .any(|monster| runtime.companion_policy(&monster.creature).is_err())
                {
                    self.states.chat.push_quest_feedback(
                        player.1,
                        "The machines have insufficient power or the trial is already running.",
                    );
                    return rejected;
                }
                let closed = crate::map::floor::BundleDoors(&map.facts);
                let blocked = super::super::super::pvp_live::pz_blocked(
                    states,
                    player.0,
                    player.1,
                    self.owner_now(),
                );
                let Ok(proof) = crate::map::floor::prepare_quest_encounter_member(
                    runtime,
                    &self.movement_cells,
                    player.0,
                    player.1,
                    expected,
                    local(trial.arrival),
                    blocked,
                    &closed,
                    true,
                ) else {
                    return Some(UseDisposition::NotPossible);
                };
                let Ok(snapshot) = runtime.commit_source_step(proof) else {
                    return rejected;
                };
                self.project_encounter_movements(
                    runtime,
                    states,
                    map,
                    vec![(player.0, player.1, expected)],
                    vec![snapshot],
                );
                group
                    .run
                    .get_or_insert_with(|| Run::new(trial, now))
                    .participants
                    .push(player);
            }
            SharedTrial::Exit { .. } => return rejected,
        }
        states.owner_wake.notify_one();
        Some(UseDisposition::Committed)
    }

    pub(super) fn drain_shared_trials(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        now: u64,
    ) {
        self.quests().drain_shared_trials(runtime, states, map, now);
    }

    pub(in crate::gameplay_transport) fn relocate_trial_players(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        run: &Run,
        destination: Position,
    ) -> bool {
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let mut players = Vec::new();
        let mut proofs = Vec::new();
        for &(actor, session) in &run.participants {
            let Ok(expected) = runtime.read_actor_position(actor) else {
                continue;
            };
            if !run.contains(expected.position())
                || states.is_dead(actor)
                || runtime.bound_attacker_lease(actor, session).is_err()
            {
                continue;
            }
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
                runtime,
                &self.movement_cells,
                actor,
                session,
                expected,
                local(destination),
                &closed,
            ) else {
                return false;
            };
            players.push((actor, session, expected));
            proofs.push(proof);
        }
        if proofs.is_empty() {
            return true;
        }
        let Ok(snapshots) = runtime.commit_quest_relocation(proofs, || true) else {
            return false;
        };
        self.project_encounter_movements(runtime, states, map, players, snapshots);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_trial_quorum_counts_distinct_live_machines_without_extending_the_window() {
        let mut group = Group::default();
        assert!(group.power(1, 10, 50));
        assert!(!group.power(1, 20, 60));
        assert!(!group.ready(2, 20));
        assert!(group.power(2, 30, 60));
        assert!(group.ready(2, 49));
        assert!(!group.ready(2, 50));
        assert!(group.power(1, 50, 90));
        assert!(group.ready(2, 59));
        assert!(!group.ready(2, 60));
    }

    #[test]
    fn shared_trial_exact_death_advances_once_and_opens_bounded_victory() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let trial = callbacks
            .iter()
            .find_map(|callback| match &callback.effects.shared_trial {
                Some(SharedTrial::Entry { trial, .. }) => Some(trial.as_ref()),
                _ => None,
            })
            .ok_or("shared trial")?;
        let (_, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(71);
        let mut run = Run::new(trial, 0);
        assert!(run.can_join((actor, session), run.join_until - 1));
        assert!(!run.can_join((actor, session), run.join_until));
        run.participants.push((actor, session));
        assert!(!run.can_join((actor, session), 1));
        assert!(!run.death(actor, 1));
        run.next = trial.waves.len();
        run.required.push(actor);
        let death_at = run.join_until - 1;
        assert!(run.death(actor, death_at));
        assert!(!run.death(actor, death_at));
        assert!(run.victory);
        assert_eq!(run.due, after_ms(death_at, trial.victory_ms));
        Ok(())
    }
}

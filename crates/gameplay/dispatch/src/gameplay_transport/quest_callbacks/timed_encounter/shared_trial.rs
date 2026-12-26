//! Shared machine windows and wave runs serviced by the quest encounter owner.
use super::*;
use world_callbacks::SharedTrial;

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::{Owner, Player, Run, after_ms};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::Group;

const RETRY_US: u64 = 250_000;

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
        let Ok(mut registry) = self.states.quest_callbacks.shared_trials.lock() else {
            return;
        };
        registry.rebind(runtime, Owner::current(runtime, map));
        registry.groups.retain(|_, group| {
            group.machines.retain(|_, expiry| *expiry > now);
            if let Some(run) = &mut group.run
                && self.advance_shared_trial(runtime, states, map, run, now)
            {
                group.run = None;
            }
            group.run.is_some() || !group.machines.is_empty()
        });
    }

    fn advance_shared_trial(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        run: &mut Run,
        now: u64,
    ) -> bool {
        if now >= run.poll_at && !run.required.is_empty() && !run.failed {
            let dead: Vec<_> = run
                .required
                .iter()
                .copied()
                .filter(|actor| runtime.retains_corpse_projection(*actor))
                .collect();
            run.poll_at = now.saturating_add(RETRY_US);
            for actor in dead {
                run.death(actor, now);
            }
        }
        if run.victory {
            personal_trial::cleanup(runtime, &mut run.spawned);
        }
        let timed_out = !run.victory && !run.failed && now >= run.timeout;
        if now < run.due && !timed_out {
            return false;
        }
        if timed_out || run.failed || run.victory || !run.required.is_empty() {
            personal_trial::cleanup(runtime, &mut run.spawned);
            if self.relocate_trial_players(runtime, states, map, run, run.trial.failure) {
                return true;
            }
            run.failed = true;
            run.victory = false;
            run.due = now.saturating_add(RETRY_US);
            return false;
        }
        let Some(wave) = run.trial.waves.get(run.next) else {
            return true;
        };
        if let Some(to) = wave.arrival {
            if !self.relocate_trial_players(runtime, states, map, run, to) {
                run.failed = true;
                run.due = now.saturating_add(RETRY_US);
                return false;
            }
            run.center = to;
        }
        let Ok(census) = runtime.positioned_melee_census() else {
            run.failed = true;
            return false;
        };
        let mut monsters = Vec::new();
        for (i, monster) in wave.monsters.iter().enumerate() {
            let at = local(monster.position);
            let clear = self.movement_cells.index().lookup(
                self.movement_cells.scope(),
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) == Ok(CollisionClass::Walkable)
                && !map.facts.quest_callback_blocked(
                    map.overlay.base(),
                    tile(monster.position),
                    false,
                )
                && !census
                    .iter()
                    .any(|(_, position, _)| position.position() == at);
            if clear && let Ok(policy) = runtime.companion_policy(&monster.creature) {
                monsters.push((monster.creature.as_str(), policy.maximum_health, at));
            } else if i < wave.required {
                run.failed = true;
                return false;
            }
        }
        let spawned = if monsters.is_empty() {
            Vec::new()
        } else {
            let Ok(spawned) = runtime.commit_quest_creature_spawn(&monsters) else {
                run.failed = true;
                return false;
            };
            spawned
        };
        run.required
            .extend(spawned.iter().take(wave.required).copied());
        run.spawned
            .retain(|actor| runtime.contains_live_creature(*actor));
        run.spawned.extend(spawned);
        run.next += 1;
        run.due = if run.required.is_empty() {
            run.trial
                .waves
                .get(run.next)
                .map_or(run.timeout, |next| after_ms(now, next.delay_ms))
        } else {
            run.poll_at = now.saturating_add(RETRY_US);
            wave.clear_within_ms
                .map_or(run.timeout, |limit| after_ms(now, limit).min(run.timeout))
        };
        false
    }

    fn relocate_trial_players(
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

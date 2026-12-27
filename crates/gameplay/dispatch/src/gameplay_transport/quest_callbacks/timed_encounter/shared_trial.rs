//! Shared machine windows and wave runs serviced by the quest encounter owner.
use super::*;
use world_callbacks::SharedTrial;

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::{Player, Run};
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::after_ms;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::Group;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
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
        self.quests()
            .shared_trial_gate(runtime, states, map, player, key, effect, expected)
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

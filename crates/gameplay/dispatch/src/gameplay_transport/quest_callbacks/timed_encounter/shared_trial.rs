//! Shared machine windows and wave runs serviced by the quest encounter owner.
#[cfg(test)]
use super::*;
#[cfg(test)]
use world_callbacks::SharedTrial;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::Run;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::after_ms;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::Group;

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
        // Winners leave by the exit during the whole victory window; strangers never do.
        let player = (actor, session);
        assert!(run.exit_ready(player, death_at));
        assert!(run.exit_ready(player, run.due - 1));
        assert!(!run.exit_ready(player, run.due));
        assert!(!run.auto_exit_ready(player, local(run.center), death_at));
        run.participants.clear();
        assert!(!run.exit_ready(player, death_at));
        Ok(())
    }
}

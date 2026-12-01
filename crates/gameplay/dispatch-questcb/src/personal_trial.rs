//! Retire only the exact actors spawned for the failed personal trial.
use crate::{ChannelRuntimeV1, foundation::ExactActorRef};

pub fn cleanup(runtime: &mut ChannelRuntimeV1, spawned: &mut Vec<ExactActorRef>) {
    for actor in spawned.drain(..) {
        let _ = runtime.remove_encounter_actor(actor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::MovementLocalPosition;

    #[test]
    fn personal_trial_cleanup_preserves_neighbours_players_and_reused_slots() -> Result<(), String>
    {
        let (mut runtime, player, session) = crate::tests::runtime_with_capacity(93, 8);
        let at = MovementLocalPosition {
            x: 32850,
            y: 32673,
            floor: 7,
        };
        let owned = runtime
            .admit_encounter_actor("oteryn:creature.terrified_elephant", 100, at)
            .map_err(|e| format!("{e:?}"))?;
        let neighbour = runtime
            .admit_encounter_actor(
                "oteryn:creature.rat",
                20,
                MovementLocalPosition { x: at.x + 1, ..at },
            )
            .map_err(|e| format!("{e:?}"))?;
        let mut spawned = vec![owned];
        cleanup(&mut runtime, &mut spawned);
        assert!(spawned.is_empty());
        assert!(runtime.read_actor_position(owned).is_err());
        assert!(runtime.read_actor_position(neighbour).is_ok());
        assert!(runtime.player_control_facts(player, session).is_ok());
        let replacement = runtime
            .admit_encounter_actor("oteryn:creature.rat", 20, at)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(replacement.actor_local_id(), owned.actor_local_id());
        assert_ne!(
            replacement.actor_local_generation(),
            owned.actor_local_generation()
        );
        // A late timer carrying a retired exact generation cannot delete a reused slot.
        cleanup(&mut runtime, &mut vec![owned]);
        assert!(runtime.read_actor_position(replacement).is_ok());
        assert!(runtime.read_actor_position(neighbour).is_ok());
        Ok(())
    }
}

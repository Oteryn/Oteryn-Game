//! Transfer only the existing actor's combat observations. This grants no House
//! attack authority and never moves a kill occurrence or its captured principal.
#[cfg(test)]
use crate::foundation::GameSessionId;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
#[cfg(test)]
use oteryn_protocol_oteryn::attack::{FightMode as WireFightMode, FightModes};
#[cfg(test)]
use oteryn_simulation_determinism::SemanticTimeMicros;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use tokio::time::{Duration, Instant};

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn house_handoff_keeps_combat_modes_and_actor_deadlines() {
        let (runtime, actor, source) =
            oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_player(144);
        let destination =
            GameSessionId::decode(&[0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 197])
                .expect("destination");
        let mut owner = ChannelAttackStates::default();
        let mut modes = FightModes::DEFAULT;
        modes.fight_mode = WireFightMode::Defensive;
        assert!(owner.set_modes(&runtime, actor, source, modes));
        let now = SemanticTimeMicros::from_micros(8_000_000);
        owner.record_hit_taken(&runtime, actor, source, now);
        let fight_until = owner
            .in_fight_until(actor, source, now)
            .expect("native hit deadline");
        let holder = Arc::new(());
        let instant = Instant::now();
        let step_until = instant + Duration::from_millis(550);
        assert_eq!(owner.begin_step(actor, &holder, instant), None);
        owner.record_step_deadline(actor, &holder, instant, Some(step_until));
        assert!(owner.house_transfer_ready(destination));
        owner.move_house(actor, source, destination);
        assert!(owner.index(actor, source).is_none());
        assert_eq!(owner.combat_state(actor, destination, now).modes, modes);
        assert_eq!(owner.combat_state(actor, destination, now).target, None);
        assert_eq!(
            owner.in_fight_until(actor, destination, now),
            Some(fight_until)
        );
        assert_eq!(owner.step_deadline(actor, instant), Some(step_until));
        assert!(!owner.house_transfer_ready(destination));
    }
}

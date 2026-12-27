//! Admission projection of BED-REGEN durable Soul/food and online residuals.
use super::house_query::host::AdmissionPosition;
use crate::foundation::WorldId;

pub(super) fn admitted_rest(decided: &AdmissionPosition, world: WorldId) -> Option<[u32; 4]> {
    match decided {
        AdmissionPosition::Stored(row) if row.record.world_id == world => row.record.rest,
        AdmissionPosition::Arrival(_, _, rest) | AdmissionPosition::Relocated(_, _, rest) => *rest,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::actor_spell::{
        ChannelSpellStates,
        tests::{FACTS, runtime_with_player},
    };
    use oteryn_simulation_determinism::SemanticTimeMicros;

    // Crystal 201189f: data/libs/systems/daily_reward.lua:1-6 unlocks HP/MP at
    // streaks 2/3, doubles them at 5/6, and unlocks soul at 7 (player.lua:789).
    // The production daily projection and resting consumer already exist on this base.
    // REGEN-PCT-4: this hungry Druid (185 max health) credits the Global floor of
    // 1 HP / 12 s per 4 s tick (a quarter point), so 30 ticks give 7 HP; 90 max
    // mana credits the floor of 2 mana per 6 s tick (20 ticks give 40).
    #[test]
    fn daily_streak_projection_credits_resting_actor_pools_at_each_unlock() -> Result<(), String> {
        use super::super::resting_area::RestingAreaSessions;
        for (streak, expected) in [
            (1, (100, 10)),
            (2, (107, 10)),
            (3, (107, 50)),
            (4, (107, 50)),
            (5, (114, 50)),
            (6, (114, 90)),
            (7, (114, 90)),
        ] {
            let (runtime, actor, session) = runtime_with_player(92);
            let mut states = ChannelSpellStates::default();
            states
                .initialize_admitted(
                    &runtime,
                    actor,
                    session,
                    FACTS,
                    (0, 0),
                    SemanticTimeMicros::from_micros(0),
                    Some((100, 10)),
                    Some([5, 0, 0, 0]),
                    None,
                )
                .ok_or("admitted actor")?;
            states
                .get_mut(&runtime, actor, session)
                .ok_or("actor")?
                .apply_owner_premium_transition(true, Some(u64::MAX))
                .map_err(|error| format!("{error:?}"))?;
            let projection = RestingAreaSessions::default();
            projection.install(session, actor, streak);
            let soul_before = states
                .get(&runtime, actor, session)
                .ok_or("actor")?
                .vitals()
                .soul;
            for second in 1..=120 {
                let (_, soul_due) = projection.cadence(session, actor, true, true, 2520, 120);
                let state = states.get_mut(&runtime, actor, session).ok_or("actor")?;
                state.set_resting_streak(streak);
                crate::spell::actor_conditions::tick(
                    state,
                    second * 1_000,
                    oteryn_gameplay_foundation::foundation::condition::TickFacts {
                        in_protection_zone: true,
                        standing_on_field: None,
                    },
                )
                .map_err(|error| format!("{error:?}"))?;
                states.apply_resting_soul(&runtime, actor, session, soul_due);
            }
            let vitals = states
                .get(&runtime, actor, session)
                .ok_or("actor")?
                .vitals();
            assert_eq!((vitals.health, vitals.mana), expected, "streak {streak}");
            // Winter Update 2026: the projection's soul cadence no longer reads the streak.
            assert_eq!(vitals.soul, soul_before + 1);
            // The stamina model recovers the top three hours at six minutes per minute.
            for (stamina, interval) in [(2339, 180), (2340, 360), (2341, 360)] {
                projection.install(session, actor, streak);
                for _ in 1..interval {
                    assert!(
                        !projection
                            .cadence(session, actor, true, true, stamina, 120)
                            .0
                    );
                }
                assert!(
                    projection
                        .cadence(session, actor, true, true, stamina, 120)
                        .0,
                    "Winter Update 2026: stamina regenerates at every streak"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn bed_regen_restores_maximum_first_meal_duration() {
        let (runtime, actor, session) = runtime_with_player(91);
        let mut states = ChannelSpellStates::default();
        let now = SemanticTimeMicros::from_micros(0);
        let maximum = crate::domain::condition::FOOD_REGENERATION_MAX_DURATION_MS;
        let rest = [5, maximum, 0, 0];
        assert!(
            states
                .initialize_admitted(
                    &runtime,
                    actor,
                    session,
                    FACTS,
                    (0, 0),
                    now,
                    None,
                    Some(rest),
                    None,
                )
                .is_some()
        );
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .map(|state| state.bed_rest_snapshot(0)),
            Some(rest)
        );
    }

    #[test]
    fn bed_regen_corrupt_restore_cannot_leave_a_retry_admissible() {
        let (runtime, actor, session) = runtime_with_player(91);
        let mut states = ChannelSpellStates::default();
        let now = SemanticTimeMicros::from_micros(0);
        let invalid_food = crate::domain::condition::FOOD_REGENERATION_MAX_DURATION_MS + 1;
        // The first meal can exceed the 20-minute refill threshold (Crystal player:feed).
        let rest = [5, 1_200_001, 1234, 567];
        assert!(
            states
                .initialize_admitted(
                    &runtime,
                    actor,
                    session,
                    FACTS,
                    (0, 0),
                    now,
                    None,
                    Some([5, invalid_food, 0, 0]),
                    None,
                )
                .is_none()
        );
        assert!(states.get(&runtime, actor, session).is_none());
        assert!(
            states
                .initialize_admitted(
                    &runtime,
                    actor,
                    session,
                    FACTS,
                    (0, 0),
                    now,
                    None,
                    Some(rest),
                    None,
                )
                .is_some()
        );
        assert!(
            states
                .initialize_admitted(
                    &runtime,
                    actor,
                    session,
                    FACTS,
                    (0, 0),
                    now,
                    None,
                    Some([100, 0, 0, 0]),
                    None,
                )
                .is_some()
        );
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .map(|s| s.bed_rest_snapshot(0)),
            Some(rest)
        );
    }
}

//! DATA for the three pinned Heart of Destruction Outburst globals.
//! Authority and source actor qualification stay with the native callback owner.

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::outburst_state::OutburstState;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn outburst_source_stored_default_and_effective_think_stage_are_distinct() {
        let state = OutburstState::default();
        assert_eq!(
            state.stage, -1,
            "Game.getStorageValue keeps the actual unset global value"
        );
        assert_eq!(
            state.source_stage(),
            0,
            "OutburstCharge.lua18 explicitly normalizes only its local think stage"
        );
        assert_eq!(
            state.stage, -1,
            "reading local normalization must not perform the lever's global mutation"
        );
    }
    #[test]
    fn outburst_source_health_is_shared_with_phases_and_never_copied_from_charging_form() {
        let mut state = OutburstState::default();
        assert_eq!(state.source_health(), 0);
        state.reset_entry();
        assert_eq!(state.source_health(), 290000);
        assert_eq!(state.source_stage(), 0);
        state.observe_health(220001).expect("actual Outburst HP");
        state.advance_phase(1).expect("source first phase");
        assert_eq!(state.source_health(), 220001);
        assert!(state.charging_death_should_restore());
        state.mark_exploded();
        assert!(!state.charging_death_should_restore());
        assert_eq!(state.source_health(), 220001);
        state.reset_entry();
        assert_eq!(state.source_health(), 290000);
        assert!(
            !state.charging_death_should_restore(),
            "lever does not reset killed storage"
        );
        state
            .advance_phase(1)
            .expect("source first phase resets killed");
        assert!(state.charging_death_should_restore());
    }
    #[test]
    fn outburst_phase_advance_is_ordered_and_preserves_health() {
        let mut state = OutburstState::default();
        state.observe_health(159999).expect("source health");
        assert!(state.advance_phase(2).is_none());
        assert_eq!(state.source_stage(), 0);
        state.advance_phase(1).expect("first source threshold");
        state.advance_phase(2).expect("second source threshold");
        assert!(state.advance_phase(2).is_none());
        assert_eq!(state.source_health(), 159999);
        assert!(state.observe_health(u64::MAX).is_none());
        assert_eq!(state.source_health(), 159999);
    }
}

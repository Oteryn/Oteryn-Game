//! The actor-end save of monk Harmony and the remaining forced Serene time
//! (`OTERYN_PLAYER_SPELL_CAST_WIRE_AND_VITALS_CONTRACT_CANDIDATE_V1` §8.2, SPELL-D8 save point 1).
//!
//! Before the Character lease is released, the Channel owner writes the actor's live values with
//! `commit_character_monk_state_save`, fenced by the current durable GameSession that owns the
//! actor. The write must commit or be fenced out before the release; while its outcome is unknown
//! the release waits. It advances the CharacterRevision, so it runs in the Character's revision
//! slot (CHAR-REV-SEQ-1); the runtime lock is taken only briefly, inside the slot, to read the
//! values, and never across the slot wait or the durable write.

use oteryn_simulation_determinism::SemanticTimeMicros;

use super::ComposedFreshAdmission;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monk_save::MonkSave;

/// The stored monk values a new runtime actor of `vocation` starts with. A Dawnport trial can
/// leave the monk vocation after a logout saved Harmony; those values mean nothing to the new
/// vocation, so it starts without them instead of being refused at every later login.
pub(super) const fn monk_values_of(
    vocation: crate::spell::Vocation,
    stored: (u8, u64),
) -> (u8, u64) {
    match vocation {
        crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk => stored,
        _ => (0, 0),
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn owner_now(&self) -> SemanticTimeMicros {
        self.owners.owner_now()
    }
}

#[cfg(test)]
#[path = "monk_save_postgres_tests.rs"]
pub(super) mod postgres_tests;

#[cfg(test)]
#[path = "monk_save_test_hooks.rs"]
pub(super) mod test_hooks;

/// A scoped simulation clock, shared by cloned owners but isolated by Channel
/// state. Real I/O, SQL deadlines and movement pacing retain their real clocks.
#[cfg(test)]
pub(super) struct TestOwnerClock {
    states: std::sync::Arc<super::channel_states::ChannelSessionStates>,
    previous: u64,
}
#[cfg(test)]
impl Drop for TestOwnerClock {
    fn drop(&mut self) {
        self.states
            .test_owner_time
            .store(self.previous, std::sync::atomic::Ordering::Relaxed);
    }
}
#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn freeze_owner_clock_for_test(&self) -> TestOwnerClock {
        let value = self.owner_now().get().saturating_add(1);
        let previous = self
            .states
            .test_owner_time
            .swap(value, std::sync::atomic::Ordering::Relaxed);
        TestOwnerClock {
            states: self.states.clone(),
            previous,
        }
    }
}

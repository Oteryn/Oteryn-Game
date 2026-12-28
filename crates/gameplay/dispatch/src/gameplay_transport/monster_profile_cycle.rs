//! Channel composition: current Item/Map reads, one native think and synchronous summons.
use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
#[cfg(test)]
use super::attack::ChannelAttackStates;
use crate::content::{QualifiedNativeEntryRoom, native_gameplay::NativeGameplayState};
use crate::foundation::ChannelRuntimeV1;
#[cfg(test)]
use oteryn_simulation_determinism::GameplayDecisionRoot;
use std::sync::Arc;

pub(super) mod memory_turn;
pub(super) mod native_callbacks;
pub(super) mod physical_spell;
pub(in crate::gameplay_transport) mod retained;
pub(super) mod source_items;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::PROFILE_CHECKOUT_BARRIER;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::{
    PROFILES_PER_PASS, ProfileTurnStop,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::{
    rotten_waves, source_heals,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::{
    with_main_native_ai_seed, with_native_ai_seed,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub(super) async fn drive_monster_profiles(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        revisions: &crate::ability::RevisionSet,
        candidates: &[crate::ai_think::targeting::TargetCandidate],
        now: u64,
        native_health_names: &super::source_names::NativeHealthNamesData,
    ) -> Result<(Option<u64>, Vec<crate::foundation::ExactActorRef>, bool), ProfileTurnStop> {
        self.monsters()
            .drive_monster_profiles(
                runtime,
                states,
                attack,
                room,
                native,
                permit,
                revisions,
                candidates,
                now,
                native_health_names,
            )
            .await
    }
}

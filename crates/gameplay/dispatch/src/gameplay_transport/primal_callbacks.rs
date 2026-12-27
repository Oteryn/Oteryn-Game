//! Source-qualified Primal Menace callbacks under the actual native creature turn.
//! Crystal 201189f the_primal_menace.lua:156-347 and hazard_primal.lua:60-80.
use super::actor_spell::ChannelSpellStates;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
#[cfg(test)]
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::{
    PrimalMenaceEffect, WaveKind,
};

mod deferred;
mod normal;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod retention_tests;
#[cfg(test)]
#[allow(unused_imports)]
use deferred::DeferredCallbacks;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use normal::PendingNormalPrimal;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::primal_callbacks::PrimalCallbacks;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_callbacks::{
    NORMAL_MAP_READ_GATE, normal_map_read_epoch_for_test,
};

pub(super) fn selected_primal_source_due(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    native: &NativeGameplayState,
    now: u64,
) -> Result<Option<u64>, ()> {
    if let Some(pending) = states.primal_callbacks.normal_pending() {
        if !pending.batch().current_for(runtime) {
            return Err(());
        }
        // This is the continuation of an actual reserved Think. Its existing
        // source preparation must finish before standalone callbacks can run.
        if !pending.source_ready() {
            return Ok(None);
        }
    }
    let Some(due) = states.primal_callbacks.next_source_due_time()? else {
        return Ok(None);
    };
    if due > now
        || super::source_death::source_work_cutoff(runtime, states)?
            .is_some_and(|cutoff| due > cutoff)
        || super::source_death::next_source_work(runtime, states, native)?
            != Some((super::source_death::SourceWorkFamily::Detached, due))
    {
        return Ok(None);
    }
    Ok(Some(due))
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_selected_primal_source_work(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        now: u64,
    ) -> Result<bool, DurabilityError> {
        self.quests()
            .drain_selected_primal_source_work(permit, now)
            .await
    }

    #[cfg(test)]
    pub(super) async fn drain_primal_pod_callbacks(&self) {
        self.quests().drain_primal_pod_callbacks().await;
    }
    pub(super) async fn drain_primal_pod_callback_unit(&self) {
        self.quests().drain_primal_pod_callback_unit().await;
    }
    #[cfg(test)]
    pub(super) async fn drain_primal_pod_creates_through(
        &self,
        cutoff: u64,
    ) -> Result<(), DurabilityError> {
        self.quests().drain_primal_pod_creates_through(cutoff).await
    }
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_primal_pod_expiries(&self) {
        self.quests().drain_primal_pod_expiries().await;
    }
}

pub(super) async fn step_in(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    committed: crate::foundation::MovementPositionSnapshot,
    now: u64,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::primal_callbacks::step_in(
        &owner.quests(),
        permit,
        actor,
        session,
        committed,
        now,
    )
    .await;
}
impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn resolve_primal_pod_steps(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), DurabilityError> {
        self.quests().resolve_primal_pod_steps(permit).await
    }
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_primal_core_prefix(
        &self,
        target: ExactActorRef,
        cutoff: u64,
    ) -> Result<(), DurabilityError> {
        self.quests().drain_primal_core_prefix(target, cutoff).await
    }
    pub(in crate::gameplay_transport) async fn drain_primal_core_prefix_with_permit(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        target: ExactActorRef,
        cutoff: u64,
    ) -> Result<(), DurabilityError> {
        self.quests()
            .drain_primal_core_prefix_with_permit(permit, target, cutoff)
            .await
    }
}

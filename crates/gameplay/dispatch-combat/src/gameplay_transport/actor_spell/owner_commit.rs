//! One physical Channel transaction and the existing player-vitals owner.
//! The guards are held through each phase: the check phase and the infallible install phase. Every fallible check,
//! clone, allocation and effect application occurs before either owner mutates. A physical
//! receipt replay never charges resources or installs another player successor.

use crate::foundation::ChannelRuntimeV1;
use crate::spell::cast::PlayerSpellState;
use crate::spell::combat_batch::{CombatBatchReceipt, Error, OwnerCombatBatch};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::{
    PlayerBatchPreflight, commit_due_batch, stage_player_batch_inner,
    stage_player_batch_with_magnitude,
};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;

pub fn stage_player_batch(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    caster_successor: Option<PlayerSpellState>,
) -> Result<PlayerBatchPreflight, SpellCastDisposition> {
    stage_player_batch_with_magnitude(runtime, states, batch, caster_successor, None)
}

pub fn stage_player_batch_with_attack(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    attack: &crate::spell::cast::PreparedWheelAttackHit,
) -> Result<PlayerBatchPreflight, SpellCastDisposition> {
    if !attack.qualify_batch(runtime, batch, &|actor, session| {
        states.get(runtime, actor, session)
    }) {
        return Err(SpellCastDisposition::Rejected);
    }
    let (first, _) = attack.component_kinds();
    let mut prepared = stage_player_batch_inner(
        runtime,
        states,
        batch,
        None,
        Some(oteryn_gameplay_dispatch_core::gameplay_transport::analyser::element(first)),
        Some(attack),
        &[],
    )?;
    prepared.stage_receive_reflection(runtime, states, &[], false)?;
    Ok(prepared)
}

/// Current source/catalogue borrows belong to this owner turn, never to a saved timer.
pub struct DueCharmCommit<'a> {
    pub states: &'a mut ChannelSpellStates,
    pub attack:
        &'a mut oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates,
    pub content: &'a crate::content::native_gameplay::NativeGameplayState,
    pub catalogue: &'a crate::content::charm_source::CanonicalCharmCatalogue,
}

impl crate::spell::delayed_execution::due_commit_seal::Sealed for DueCharmCommit<'_> {}

impl crate::spell::delayed_execution::DueCombatCommit for DueCharmCommit<'_> {
    fn commit_due_combat(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        payload: &crate::spell::delayed_execution::TimerPayload,
        batch: &OwnerCombatBatch,
    ) -> Result<CombatBatchReceipt, crate::spell::delayed_execution::Error> {
        use crate::spell::delayed_execution::Error;
        use crate::spell::delayed_execution::TimerPayload;
        let (inputs, magnitude) = match payload {
            TimerPayload::Strike(saved) => {
                let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
                (&resolved.augments, &resolved.magnitude)
            }
            TimerPayload::OrdinaryCombat(saved) => {
                let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
                (&resolved.augments, &resolved.magnitude)
            }
            _ => return commit_due_batch(runtime, self.states, payload, batch, None),
        };
        // A physical replay must not evaluate a new assignment or inspect old live preimages.
        if !runtime
            .stage_spell_batch(batch)
            .map_err(Error::Batch)?
            .will_apply()
        {
            return commit_due_batch(runtime, self.states, payload, batch, inputs.children.get());
        }
        if inputs.children.get().is_none() {
            let prepared = crate::gameplay_transport::actor_spell::native_combat_cast::outgoing_charms::prepare_due_children(
                runtime,
                self.states,
                self.content,
                self.catalogue,
                batch,
                inputs,
            )
            .map_err(Error::Batch)?;
            inputs
                .children
                .set(prepared)
                .map_err(|_| Error::InvalidPayload)?;
        }
        let receipt =
            commit_due_batch(runtime, self.states, payload, batch, inputs.children.get())?;
        self.attack.record_committed_pve_spell_hit(
            runtime,
            batch,
            &receipt,
            magnitude.has_resisted_pve_hit(),
        );
        Ok(receipt)
    }
}

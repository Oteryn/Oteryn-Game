//! Current Item revision resolution under the same spell lane as native preparation.

use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::NativeCastDispatch;
use crate::gameplay_transport::actor_spell::native_combat_cast::rune_item_cast::{
    current_revision as current_rune_revision, source_context as rune_source_context,
};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn current_legacy_rune_revision(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        rune: &ItemSpellCastIntent,
        legacy: &LegacyRuneUse,
    ) -> Result<u64, NativeCastDispatch> {
        let Some(content) = self.active_generation.and_then(|a| a.native_gameplay()) else {
            return Err(NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            ));
        };
        let Some(room) = self.host.rooms().gate_native_combat_cast() else {
            return Err(NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            ));
        };
        let Some(spell) = self.spells.indexed(rune.intent.spell) else {
            return Err(NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            ));
        };
        let current = match FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(session)
            .await
        {
            Ok((current, _)) => current,
            Err(error) => {
                return Err(self
                    .settle_unreached_rune(
                        "rune_session",
                        &error.into(),
                        actor,
                        session,
                        command_id,
                    )
                    .await);
            }
        };
        let Some(fence) = oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)
        else {
            return Err(NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            ));
        };
        if fence != legacy.fence {
            return Err(NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            ));
        }
        let Ok(command) =
            crate::foundation::CommandId::new(command_id).map(|id| CommandRef::new(session, id))
        else {
            return Err(NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            ));
        };
        let (source, placement) = {
            let runtime = self.runtime.lock().await;
            rune_source_context(session, &runtime, room, content, spell).map_err(|_| {
                NativeCastDispatch::Outcome(oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected())
            })?
        };
        let Some(pass) = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                None
            }
        }) else {
            return Err(NativeCastDispatch::Pending);
        };
        let mut context = (self, permit, source, placement, content);
        let revision = pass.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
                let (owner, permit, source, placement, content) = context;
                let mut tx = crate::durability::spell_item_transaction::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = crate::durability::spell_item_transaction::assert_spell_item_authority_in_transaction(
                    &mut tx, permit, owner.root, owner.character, owner.holder, &fence, command, content.source_digest(),
                ).await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                current_rune_revision(&mut tx, &authority, source, placement, content, rune.rune_item_instance)
                    .await.map_err(|_| crate::durability::DurabilityError::Unavailable)
            })).await;
        match revision {
            Ok(revision) => Ok(revision),
            Err(_) => Err(NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            )),
        }
    }
}

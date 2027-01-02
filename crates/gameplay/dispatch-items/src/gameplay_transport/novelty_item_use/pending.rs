//! A cancelled ordinary USE keeps its prepared owner effect until its exact
//! receipt is known. Reconciliation never executes the item action again.

use crate::foundation::{ExactActorRef, GameSessionId, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_items::novelty_items::NoveltyKind;
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn reconcile_pending_item_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        if !self
            .states
            .spell_states
            .lock()
            .await
            .pending_item_effects
            .iter()
            .any(|memo| memo.actor == actor && memo.request.command.game_session_id() == session)
        {
            return true;
        }
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return false;
        };
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return false;
        };
        let (fence, request, cosmetic) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let Some(memo) = states.pending_item_effects.iter().find(|memo| {
                memo.actor == actor && memo.request.command.game_session_id() == session
            }) else {
                return true;
            };
            // Control loss may already be marked, but the same actor, session
            // and qualified scope must still own the retained successor.
            let current = match memo.fence.runtime_scope {
                RuntimeScopeRefV1::Channel { .. } => {
                    runtime.binding().runtime_scope() == memo.fence.runtime_scope
                        && runtime.binding().scope_generation()
                            == memo.fence.scope_ownership_generation
                        && runtime.player_control_facts(actor, session).is_ok()
                }
                RuntimeScopeRefV1::Instance { .. } => {
                    runtime
                        .house_actor_state(actor, session)
                        .is_ok_and(|house| {
                            house.scope == memo.fence.runtime_scope
                                && house.generation == memo.fence.scope_ownership_generation
                        })
                        && runtime.house_player_control_facts(actor, session).is_ok()
                }
            };
            if !current {
                return false;
            }
            (
                memo.fence,
                memo.request.clone(),
                memo.effects.kind == NoveltyKind::Cosmetic,
            )
        };
        let content = NativeItemWeights(native).for_admission(&self.0);
        // The existing owner takes the original command's transaction advisory
        // lock before reading history. Absence therefore proves that its former
        // writer has ended without a commit; it is safe to release the memo.
        let result = self
            .root
            .consume_transform_detailed(
                &permit,
                self.character,
                self.holder,
                fence,
                request.clone(),
                native,
                &content,
                true,
            )
            .await;
        match result {
            Ok(Some(receipt)) => {
                // History establishes the outcome, never current permission to install
                // its prepared live successor. Known refusals and absence need no install.
                if receipt.disposition == UseDisposition::Committed
                    && !self.pending_item_owner_current(actor, fence).await
                {
                    return false;
                }
                if cosmetic {
                    self.finish_cosmetic_item(actor, &request, receipt)
                        .await
                        .is_ok()
                } else {
                    self.host
                        .finish_novelty_item(actor, &request, receipt)
                        .await
                        .is_ok()
                }
            }
            Ok(None) => {
                self.states
                    .spell_states
                    .lock()
                    .await
                    .release_novelty_effect(actor, &request);
                true
            }
            Err(_) => false,
        }
    }
}

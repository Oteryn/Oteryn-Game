//! Move the existing actor's data across one committed native House handoff.
//! The new GameSession has its own ingress; clocks, vitals and owned values do
//! not become a new login. Saved CommandRefs and unresolved writers never move.
use super::*;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::ComposedFreshAdmission;

use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::house_transfer::current_owner;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Finish the existing source checkpoints before entering the exclusive
    /// handoff lane. Unknown outcomes retain that source and its original work.
    pub(in crate::gameplay_transport) async fn prepare_house_transfer_checkpoints(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<bool, crate::durability::DurabilityError> {
        if !crate::gameplay_transport::item_use::gourmet::checkpoint(self, actor, session, true)
            .await
        {
            return Ok(false);
        }
        let source_scope = {
            let runtime = self.runtime.lock().await;
            let Some((_, scope)) = current_owner(&runtime, actor, session) else {
                return Ok(false);
            };
            scope
        };
        if matches!(source_scope, RuntimeScopeRefV1::Channel { .. }) {
            Ok(matches!(
                self.save_spell_training_checked(actor, session, true)
                    .await?,
                TrainingSave::Saved | TrainingSave::NotApplicable
            ))
        } else {
            // No generic training/Prey writer is admitted in a House. The
            // in-lane preflight requires its carried source work to be clean.
            Ok(true)
        }
    }
}

//! Flask-on-dispenser is an ordinary USE_WITH, composed with the item action owner.
use super::*;
use crate::durability::consume_transform::ConsumeTransformResult;
use crate::foundation::GameSessionId;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::dispenser::{DISPENSER_ACK_BARRIER, DISPENSER_COLLISION_BARRIER, DISPENSER_LOST_ACK};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn with_dispenser_lost_ack<F: std::future::Future>(
        &self,
        future: F,
    ) -> F::Output {
        self.items().with_dispenser_lost_ack(future).await
    }

    pub(in crate::gameplay_transport) async fn use_dispenser(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_dispenser(actor, command, intent, source, target)
            .await
    }

    pub(in crate::gameplay_transport) async fn finish_dispenser(
        &self,
        session: GameSessionId,
        receipt: Option<ConsumeTransformResult>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(receipt) = receipt else {
            return Ok(None);
        };
        if receipt.disposition == UseDisposition::Committed {
            #[cfg(test)]
            if receipt.fresh && DISPENSER_LOST_ACK.try_with(|()| ()).is_ok() {
                return Err(());
            }
            let dispenser = &receipt.effects["dispenser"];
            let remaining = dispenser["after"].as_u64();
            #[cfg(test)]
            if receipt.fresh
                && DISPENSER_ACK_BARRIER
                    .try_with(|ready| ready.notify_one())
                    .is_ok()
            {
                std::future::pending::<()>().await;
            }
            if remaining == Some(0) && dispenser["source_kind"].as_i64() == Some(3) {
                #[cfg(test)]
                if let Ok(barrier) = DISPENSER_COLLISION_BARRIER.try_with(std::sync::Arc::clone) {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                }
                self.states.loop_ground.invalidate();
                match super::super::loop_move::reconcile_cask_collision(self).await {
                    // The invalidated collision pin is rebuilt by the next movement preflight.
                    crate::durability::CheckoutOutcome::Acquired(())
                    | crate::durability::CheckoutOutcome::Busy(_) => {}
                    crate::durability::CheckoutOutcome::Failed(error) => {
                        super::super::operator_event(&format!(
                            "event=dispenser_cask_collision_failed error={error:?}"
                        ));
                    }
                }
            }
            if receipt.fresh
                && let Some(charges) = remaining
            {
                self.states.loop_ground.invalidate();
                self.states
                    .chat
                    .push_quest_feedback(session, &format!("Remaining {charges} charges."));
            }
        }
        Ok(Some(UseOutcome {
            disposition: receipt.disposition,
            ..UseOutcome::rejected()
        }))
    }
}

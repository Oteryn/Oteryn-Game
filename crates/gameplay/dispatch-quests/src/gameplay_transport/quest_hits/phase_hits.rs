use super::*;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub(super) async fn drain_phase_hits(&self) -> Result<bool, crate::durability::HolderBusy> {
        let queue = self.states.attack.lock().await.kills().clone();
        for pending in queue.phase_hits() {
            let fence = match self.current_quest_fence_durable(pending.session).await {
                Ok(fence) => fence,
                Err(error) => return error.holder_busy().map_or(Ok(false), Err),
            };
            if let Some(fence) = fence
                && fence.character_id.as_bytes() == pending.lease.character_id().as_bytes()
                && fence.character_lease_generation == pending.lease.generation()
                && {
                    let runtime = self.runtime.lock().await;
                    runtime.owner_fence().is_ok()
                        && runtime.bound_attacker_lease(pending.actor, pending.session)
                            == Ok(pending.lease)
                }
                && let Err(error) = self
                    .root
                    .apply_phase_hit(
                        self.character,
                        self.holder,
                        fence,
                        self.reset_epoch,
                        pending.kind,
                    )
                    .await
            {
                return error.holder_busy().map_or(Ok(false), Err);
            }
            queue.acknowledge_phase_hit(pending);
        }
        Ok(queue.phase_hits().is_empty())
    }
}

//! Deferred native-hit credit uses the same revision and session owners as native kills.

use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::QuestTransitionOutcome;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use std::sync::Arc;
mod phase_hits;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn drain_native_quest_hits(&self) -> bool {
        self.drain_native_quest_hits_typed().await.unwrap_or(false)
    }

    pub async fn drain_native_quest_hits_typed(
        &self,
    ) -> Result<bool, crate::durability::HolderBusy> {
        if !self.drain_phase_hits().await? {
            return Ok(false);
        }
        let pending = {
            let attack = self.states.attack.lock().await;
            let Ok(cache) = attack.kills().1.lock() else {
                return Ok(false);
            };
            cache.hits.pending()
        };
        for pending in pending {
            let Some(catalogue) = &self.quest_catalogue else {
                return Ok(false);
            };
            let fence = match self.current_quest_fence_durable(pending.session).await {
                Ok(Some(fence)) => Some(fence),
                Ok(None) => None,
                Err(error) => return error.holder_busy().map_or(Ok(false), Err),
            };
            let mut accepted = false;
            if let Some(fence) = fence {
                let live = {
                    let runtime = self.runtime.lock().await;
                    runtime.owner_fence().is_ok()
                        && runtime.bound_attacker_lease(pending.actor, pending.session)
                            == Ok(pending.lease)
                };
                if live
                    && pending.current_for(catalogue)
                    && fence.character_id.as_bytes() == pending.lease.character_id().as_bytes()
                    && fence.character_lease_generation == pending.lease.generation()
                {
                    let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
                    let outcome = slot
                        .commit_native_quest_hit_with_admission(
                            self.root,
                            self.character,
                            self.holder,
                            fence,
                            &pending.hit,
                            Arc::clone(catalogue),
                            &self.premium_coordinator,
                        )
                        .await;
                    drop(slot);
                    match outcome {
                        Ok(
                            QuestTransitionOutcome::Committed(_)
                            | QuestTransitionOutcome::AlreadyCommitted(_),
                        ) => accepted = true,
                        Ok(
                            QuestTransitionOutcome::Refused(_)
                            | QuestTransitionOutcome::ObligationClosed,
                        ) => {}
                        Err(CharacterProgressionError::Unavailable(error)) => {
                            self.schedule_quest_refresh(pending.session);
                            return error.holder_busy().map_or(Ok(false), Err);
                        }
                        Err(CharacterProgressionError::CharacterRevisionMismatch) => {
                            self.schedule_quest_refresh(pending.session);
                            return Ok(false);
                        }
                        Err(error) => {
                            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                                &format!("quest_hit_refused reason={error:?}"),
                            )
                        }
                    }
                }
            }
            {
                let attack = self.states.attack.lock().await;
                let Ok(mut cache) = attack.kills().1.lock() else {
                    return Ok(false);
                };
                cache.hits.acknowledge(&pending);
            }
            if accepted {
                self.refresh_quest_session(pending.session, false).await;
            } else {
                self.schedule_quest_refresh(pending.session);
            }
        }
        let attack = self.states.attack.lock().await;
        let Ok(cache) = attack.kills().1.lock() else {
            return Ok(false);
        };
        Ok(!cache.hits.has_pending())
    }
}

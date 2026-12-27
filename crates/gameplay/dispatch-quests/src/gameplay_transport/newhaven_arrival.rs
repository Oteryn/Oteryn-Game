//! Reconcile the confirmed travel commit, place once, then consume its obligation.

use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionRetryBudget, refuse_arrival};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn consume_admitted_newhaven_arrival(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        session: GameSessionId,
        actor: ExactActorRef,
        decided: Option<
            &oteryn_gameplay_dispatch_core::gameplay_transport::last_position::AdmissionPosition,
        >,
    ) -> bool {
        let Some(oteryn_gameplay_dispatch_core::gameplay_transport::last_position::AdmissionPosition::Arrival(pending, vitals, rest)) = decided else {
            if !self
                .host.consume_admitted_respawn(budget, session, actor, decided)
                .await
            {
                return false;
            }
            return self
                .host.complete_tutorial_islet_admission(budget, actor, session)
                .await;
        };
        let mut fence = match self.current_quest_fence_within(budget, session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return refuse_arrival("arrival_fence", "session_ended"),
            Err(()) => return refuse_arrival("arrival_fence", "unavailable"),
        };
        let placed = {
            let runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err()
                || runtime.owner_fence().is_err()
            {
                return refuse_arrival("arrival_actor", "not_current");
            }
            let Ok(position) = runtime.read_actor_position(actor) else {
                return refuse_arrival("arrival_actor", "unpositioned");
            };
            let mut placed = self.placed_record(&runtime, position.position());
            placed.record.vitals = *vitals;
            placed.record.rest = *rest;
            placed
        };
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let Ok(revision) = budget
            .retry_unavailable(async || {
                slot.cursor(self.root, self.character)
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)
            })
            .await
        else {
            return refuse_arrival("arrival_revision", "unavailable");
        };
        fence.expected_character_revision = revision;
        let consumed = budget
            .retry_refused_pass(
                |error| {
                    matches!(
                        error,
                        crate::durability::npc_travel::TravelStoreError::Storage(error)
                            if error.is_holder_unavailable()
                    )
                },
                async || {
                    self.root
                        .consume_npc_pending_arrival_placed(
                            self.character,
                            self.holder,
                            fence,
                            pending.occurrence,
                            placed,
                        )
                        .await
                },
            )
            .await;
        slot.observe_home_town();
        if let Err(error) = consumed {
            return refuse_arrival("arrival_consumption", format_args!("{error:?}"));
        }
        self.track_respawned(session, actor, &placed, fence);
        true
    }
}

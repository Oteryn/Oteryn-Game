//! Reconcile the confirmed travel commit, place once, then consume its obligation.
use super::newhaven_travel::TravelOutcome;
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn newhaven_chase_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(StepOutcome, Option<Duration>)> {
        if self.states.newhaven_travel.held(session) {
            return None;
        }
        self.chase_step_now(actor, session).await
    }

    pub(super) async fn consume_admitted_newhaven_arrival(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        session: GameSessionId,
        actor: ExactActorRef,
        decided: Option<&last_position::AdmissionPosition>,
    ) -> bool {
        self.quests()
            .consume_admitted_newhaven_arrival(budget, session, actor, decided)
            .await
    }

    /// Whether the held Newhaven travel has a known outcome.
    pub(super) async fn newhaven_travel_settled(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.reconcile_newhaven_travel(actor, session)
            .await
            .is_some()
    }

    pub(super) async fn reconcile_newhaven_travel(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<TravelOutcome> {
        self.quests()
            .reconcile_newhaven_travel(actor, session)
            .await
    }
}

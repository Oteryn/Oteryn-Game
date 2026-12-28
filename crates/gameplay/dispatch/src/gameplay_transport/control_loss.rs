use super::*;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::control_loss::{
    CONTROL_LOSS_TEST_GRACE_SECONDS, LOSS_PUBLICATION_BARRIER, LOSS_RECONCILIATION_PROBE,
    LossReconciliationProbe,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The account that a session without a live controller belongs to.
    pub(super) fn activity_account(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
        self.activity_runtimes.account_for(admitted)
    }

    /// The connection that follows this one through committed activity switches.
    pub(super) fn activity_successor(&self, admitted: AdmittedSession) -> AdmittedSession {
        self.activity_runtimes.current_connection(admitted)
    }

    pub(super) async fn lose_control_for_cause(
        &self,
        admitted: AdmittedSession,
        wait: Duration,
        reset: Option<&crate::durability::world_reset::RetiringWorldReset>,
    ) -> ControlLossResult {
        let Some(actor) = admitted.runtime_actor else {
            return ControlLossResult::NotApplicable;
        };
        let Some(controller) = admitted.controller else {
            return self.recorded_activity_control_loss(admitted).await;
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        let current = self.activity_successor(admitted);
        if current.game_session_id != admitted.game_session_id
            || current.item_fence != admitted.item_fence
        {
            return ControlLossResult::Unknown;
        }
        if let Some(result) = Box::pin(self.finish_kept_logout(admitted, controller)).await {
            return result;
        }
        let cause = reset.map_or(ControlLossCauseV1::AuthoritativeUnexpectedLoss, |reset| {
            reset.loss_cause()
        });
        self.commit_loss_cause(
            admitted.game_session_id,
            actor,
            controller,
            cause,
            Some(admitted),
        )
        .await
    }

    async fn recorded_activity_control_loss(&self, admitted: AdmittedSession) -> ControlLossResult {
        self.combat().recorded_activity_control_loss(admitted).await
    }

    #[cfg(test)]
    pub(super) async fn commit_control_loss(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        controller: ControllerBinding,
    ) -> ControlLossResult {
        self.combat()
            .commit_control_loss(session, actor, controller)
            .await
    }
    async fn commit_loss_cause(
        &self,
        game_session_id: GameSessionId,
        actor: ExactActorRef,
        controller: ControllerBinding,
        cause: ControlLossCauseV1,
        admitted: Option<AdmittedSession>,
    ) -> ControlLossResult {
        self.combat()
            .commit_loss_cause(game_session_id, actor, controller, cause, admitted)
            .await
    }
}

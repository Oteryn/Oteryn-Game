//! Core part of `gameplay_transport::composed_admission::admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// The current assignment still names this node incarnation and matches
    /// the exact committed assignment this runtime was composed from.
    pub async fn reserve_precondition(&self) -> Result<(), AdmissionRefusal> {
        use AdmissionRefusal::{Rejected, Unavailable};
        if self
            .current_assignment_precondition()
            .await
            .map_err(|_| Unavailable)?
        {
            Ok(())
        } else {
            Err(Rejected)
        }
    }

    pub(super) async fn current_assignment_precondition(
        &self,
    ) -> Result<bool, crate::durability::runtime_scope_assignment::AssignmentError> {
        let scope = RuntimeScopeRefV1::channel(self.world_id, self.channel_id);
        let assignment = self.root.read_runtime_scope_assignment(scope).await?;
        Ok(self.assignment_is_current(assignment).await)
    }

    pub async fn assignment_is_current(
        &self,
        assignment: Option<crate::durability::runtime_scope_assignment::RuntimeScopeAssignment>,
    ) -> bool {
        let Some(assignment) = assignment else {
            return false;
        };
        let fact = self.holder.fact();
        let binding = self.runtime.lock().await.binding();
        assignment.state == AssignmentState::Assigned
            && assignment.holder == Some(fact)
            && binding.matches_committed_assignment(
                self.world_id,
                self.channel_id,
                fact.node_id(),
                fact.registration_revision(),
                assignment.ownership_generation,
                assignment.source_revision,
                &assignment.decision_identity,
            )
    }

    pub async fn rollback_runtime_player(
        &self,
        reservation: PlayerActorReservation,
    ) -> Result<(), AdmissionRefusal> {
        self.runtime
            .lock()
            .await
            .rollback_definitely_uncommitted(reservation)
            .map_err(|_| AdmissionRefusal::Unavailable)
    }
}

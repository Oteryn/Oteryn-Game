//! The registered source GlobalEvent belongs to the actual scope owner, not a
//! boss or a Player. Deadlines use its monotonic execution clock, never SQL UTC.
#[cfg(test)]
use super::{ComposedFreshAdmission, source_death::KillDrainError};
#[cfg(test)]
use crate::durability::spell_owner_commit::SpellLanePermit;

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drive_spite_global_due(
        &self,
        permit: &SpellLanePermit,
        now_us: u64,
    ) -> Result<bool, KillDrainError> {
        self.monsters().drive_spite_global_due(permit, now_us).await
    }
}

#[cfg(test)]
mod tests {
    use crate::durability::spell_item_transaction::SpellItemError;
    use crate::durability::{DurabilityError, SqlxFailureClass};
    use crate::gameplay_transport::{OWNER_FENCE_REFUSALS, source_commit_definitely_rejected};

    #[test]
    fn spite_commit_rejection_discards_the_pending_fire() {
        for error in [
            SpellItemError::Durability(DurabilityError::CommitRejected),
            SpellItemError::Rejected("Ground custody belongs to an unreconciled scope generation"),
            SpellItemError::Rejected("not enough room"),
        ] {
            assert!(source_commit_definitely_rejected(&error), "{error:?}");
        }
    }

    #[test]
    fn spite_owner_fence_refusal_retains_the_pending_fire() {
        for reason in OWNER_FENCE_REFUSALS {
            assert!(!source_commit_definitely_rejected(
                &SpellItemError::Rejected(reason)
            ));
        }
    }

    #[test]
    fn spite_commit_unknown_outcome_retains_the_pending_fire() {
        assert!(!source_commit_definitely_rejected(
            &DurabilityError::CommitOutcomeUnknown.into()
        ));
    }

    /// A lost snapshot, a deadlock or a refused lock at the COMMIT wrote nothing and says nothing
    /// about the callback: it stays and is sent again under the same id.
    #[test]
    fn spite_commit_passing_failure_retains_the_pending_fire() {
        for class in [
            SqlxFailureClass::ServerCondition,
            SqlxFailureClass::Deadlock,
            SqlxFailureClass::RetryableStatement,
        ] {
            assert!(!source_commit_definitely_rejected(
                &DurabilityError::Database(class).into()
            ));
        }
    }
}

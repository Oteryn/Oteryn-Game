//! Retain the canonical completion through the existing fenced empty-corpse writer.
use super::*;
#[cfg(test)]
use crate::durability::item_mint::ItemMintError;
#[cfg(test)]
use crate::durability::item_mint_audit::RL08_RETRY_WORK_UNITS_MAX;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::uncredited::SourceCorpseMint;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_uncredited_source_corpse(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<KillOutcome, KillDrainError> {
        self.monsters().drain_uncredited_source_corpse(permit).await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    fn unknown_attempt() -> SourceCorpseMint {
        let mut mint = SourceCorpseMint::Ready {
            absence_proven: false,
        };
        assert_eq!(mint.begin_attempt(), Some(false));
        mint.attempted(
            Err(ItemMintError::Unavailable(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            )),
            false,
        );
        mint
    }

    #[test]
    fn capacity_without_successful_reconciliation_cannot_release_the_source() {
        let mut mint = SourceCorpseMint::Ready {
            absence_proven: false,
        };
        assert_eq!(mint.begin_attempt(), Some(false));
        mint.attempted(Err(ItemMintError::CapacityExceeded), false);
        mint.reconciled(
            Err(ItemMintError::CapacityExceeded),
            RL08_RETRY_WORK_UNITS_MAX,
        );
        assert!(matches!(
            mint,
            SourceCorpseMint::Reconcile {
                terminal_refusal: true
            }
        ));
        assert_eq!(
            mint.begin_attempt(),
            None,
            "no repeated writer or replacement candidate"
        );
    }

    #[test]
    fn last_reconciliation_unit_keeps_certain_absence_terminal() {
        let mut mint = unknown_attempt();
        mint.reconciled(Ok(None), RL08_RETRY_WORK_UNITS_MAX);
        assert!(matches!(mint, SourceCorpseMint::Absent));
        assert_eq!(
            mint.begin_attempt(),
            None,
            "a proven exhausted cause needs no fourth write"
        );
    }

    #[test]
    fn cancelled_retry_invalidates_the_previous_absence_before_await() {
        let mut mint = unknown_attempt();
        mint.reconciled(Ok(None), 2);
        assert_eq!(mint.begin_attempt(), Some(true));
        // No result reaches `attempted`: the owner future was cancelled while
        // the last possible write might still commit. Exhaustion proves nothing.
        mint.reconciled(
            Err(ItemMintError::CapacityExceeded),
            RL08_RETRY_WORK_UNITS_MAX,
        );
        assert!(matches!(
            mint,
            SourceCorpseMint::Reconcile {
                terminal_refusal: false
            }
        ));
    }

    #[test]
    fn certain_retry_refusal_preserves_the_previous_cause_locked_absence() {
        let mut mint = unknown_attempt();
        mint.reconciled(Ok(None), 2);
        assert_eq!(mint.begin_attempt(), Some(true));
        mint.attempted(Err(ItemMintError::CapacityExceeded), true);
        assert!(matches!(mint, SourceCorpseMint::Absent));
    }

    #[test]
    fn integrity_conflict_cannot_be_acknowledged_as_an_absent_corpse() {
        let mut mint = unknown_attempt();
        mint.reconciled(Err(ItemMintError::ConflictingCause), 2);
        mint.reconciled(Ok(None), RL08_RETRY_WORK_UNITS_MAX);
        assert!(matches!(mint, SourceCorpseMint::Conflict));
        assert_eq!(mint.begin_attempt(), None);
    }
}

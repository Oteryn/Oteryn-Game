//! Retain the canonical completion through the existing fenced empty-corpse writer.
use super::*;
use crate::durability::item_mint::{ItemMintError, ItemMintOutcome};
use crate::durability::item_mint_audit::RL08_RETRY_WORK_UNITS_MAX;

use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::uncredited::SourceCorpseMint;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::uncredited::PendingSourceCorpse;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A retained corpse owns the turn until its MINT result can be proved.
    pub(in crate::gameplay_transport) async fn drain_uncredited_source_corpse(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<KillOutcome, KillDrainError> {
        let retained = {
            self.states
                .spell_states
                .lock()
                .await
                .source_death_corpse
                .clone()
        };
        let Some(retained) = retained else {
            return Ok(KillOutcome::Idle);
        };
        // The Arc stays in Channel state across cancellation; the non-Clone candidate keeps
        // its original durable identities and writer budget across every retry.
        let mut pending = retained.lock().await;
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Err(KillDrainError::local(()));
        };
        {
            let runtime = self.runtime.lock().await;
            if !pending.completed.current_for(&runtime)
                || native.source_digest() != pending.completed.begin().content_digest()
            {
                return Err(KillDrainError::local(()));
            }
        }
        if pending.candidate.is_none() {
            let candidate = self
                .root
                .freeze_item_mint(self.character, self.holder, pending.request.clone())
                .await?;
            pending.candidate = Some(candidate);
        }
        if matches!(pending.mint, SourceCorpseMint::Ready { .. })
            && pending.children.is_empty()
            && let Some(source) = &pending.rotten_loot
        {
            let Some(corpse) = pending.candidate.as_ref() else {
                return Err(KillDrainError::local(()));
            };
            let Ok(request) = source.uncredited_child_request(native, &pending.completed, corpse)
            else {
                return Err(KillDrainError::local(()));
            };
            if let Some(request) = request {
                let child = self
                    .root
                    .freeze_kill_loot_entry(self.character, self.holder, request)
                    .await?;
                pending.children.push(child);
            }
        }
        if let Some(absence_before_attempt) = pending.mint.begin_attempt() {
            let PendingSourceCorpse {
                completed,
                candidate,
                rotten_loot,
                children,
                ..
            } = &mut *pending;
            let Some(candidate) = candidate.as_mut() else {
                return Err(KillDrainError::local(()));
            };
            let outcome = if let Some(source) = rotten_loot {
                self.root
                    .commit_uncredited_bakragore_corpse_loot(
                        permit,
                        self.character,
                        self.holder,
                        native,
                        completed,
                        source,
                        candidate,
                        children,
                    )
                    .await
                    .and_then(|outcomes| {
                        if outcomes.len() != children.len() + 1
                            || outcomes.iter().any(|outcome| {
                                !matches!(
                                    outcome,
                                    ItemMintOutcome::Committed(_)
                                        | ItemMintOutcome::AlreadyCommitted(_)
                                )
                            })
                        {
                            // A malformed success cannot establish absence after a write.
                            return Err(ItemMintError::ConflictingCandidate);
                        }
                        outcomes
                            .into_iter()
                            .next()
                            .ok_or(ItemMintError::ConflictingCandidate)
                    })
            } else {
                self.root
                    .commit_uncredited_source_corpse_mint(
                        permit,
                        self.character,
                        self.holder,
                        native,
                        completed,
                        candidate,
                    )
                    .await
            };
            if let Err(ItemMintError::Unavailable(error)) = outcome {
                return Err(error.into());
            }
            pending.mint.attempted(outcome, absence_before_attempt);
        }
        if matches!(pending.mint, SourceCorpseMint::Reconcile { .. }) {
            let Some(candidate) = pending.candidate.as_mut() else {
                return Err(KillDrainError::local(()));
            };
            // Exhaustion without a successful cause-locked read remains Unknown.
            // Never re-freeze this cause to obtain new identities or work units.
            // The retained Bakragore batch commits its parent, source witness and exact
            // selected child in one transaction; the cause-locked parent read therefore
            // proves that whole batch committed or that none of it did.
            if candidate.work_units_used() >= RL08_RETRY_WORK_UNITS_MAX {
                return Err(KillDrainError::local(()));
            }
            let reconciled = self
                .root
                .reconcile_item_mint(self.character, candidate)
                .await;
            let used = candidate.work_units_used();
            if let Err(ItemMintError::Unavailable(error)) = reconciled {
                return Err(error.into());
            }
            pending.mint.reconciled(reconciled, used);
        }
        let mut runtime = self.runtime.lock().await;
        if !pending.completed.current_for(&runtime) {
            return Err(KillDrainError::local(()));
        }
        let Ok(mut states) = self.states.spell_states.try_lock() else {
            return Err(KillDrainError::local(()));
        };
        if !states
            .source_death_corpse
            .as_ref()
            .is_some_and(|current| std::sync::Arc::ptr_eq(current, &retained))
        {
            return Err(KillDrainError::local(()));
        }
        // The plain-body ACK must never escape as an openable corpse while
        // waiting for Channel state. Bind, release and clear in this one turn.
        match &pending.mint {
            SourceCorpseMint::Committed(committed) => {
                if runtime
                    .bind_corpse_item(
                        pending.completed.actor(),
                        committed.item_instance_id,
                        &pending.request.item.family,
                        &pending.request.item.production_key,
                        &pending.request.item.revision_ref,
                    )
                    .is_err()
                {
                    return Err(KillDrainError::local(()));
                }
            }
            SourceCorpseMint::Absent => {}
            SourceCorpseMint::Ready { .. }
            | SourceCorpseMint::Reconcile { .. }
            | SourceCorpseMint::Conflict => return Err(KillDrainError::local(())),
        }
        if pending.completed.begin().definition_key() == "oteryn:creature.outburst"
            && states
                .native_callbacks
                .acknowledge_outburst_null_death(&runtime, &pending.completed)
                .is_err()
        {
            return Err(KillDrainError::local(()));
        }
        let released = if matches!(pending.mint, SourceCorpseMint::Absent) {
            runtime.release_unminted_source_corpse_projection(&pending.completed)
        } else {
            runtime.release_uncredited_source_corpse_projection(&pending.completed)
        };
        if released.is_err() {
            return Err(KillDrainError::local(()));
        }
        self.states.loop_ground.invalidate();
        states.source_death_corpse = None;
        Ok(KillOutcome::Worked)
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

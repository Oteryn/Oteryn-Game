use super::*;
use crate::gameplay_transport::game_reconnect_key::{
    VALIDITY_SECONDS, VerifiedGameProof, digest, is_game_proof,
};
use crate::gameplay_transport::listener::{LossSignal, transport_loss_signal};
use crate::gameplay_transport::resume::{check_fast_session, invalid_game_proof};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn resume_session(
        &self,
        attempt: connection::ResumeAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        // No lookup, evidence refresh or session-dependent wait before bearer verification.
        let fast_proof = if is_game_proof(attempt.recovery_material) {
            if !connection::fast_reconnect_exchange::present() {
                return Err(invalid_game_proof());
            }
            let key = self
                .states
                .game_reconnect_key
                .as_ref()
                .and_then(|key| key.load_current().ok())
                .ok_or_else(invalid_game_proof)?;
            let (session, expires_at) = key
                .authenticate(
                    attempt.recovery_material,
                    attempt.game_session_id,
                    self.world_id,
                )
                .ok_or_else(invalid_game_proof)?;
            Some(VerifiedGameProof {
                key: Arc::new(key),
                session,
                expires_at,
            })
        } else {
            None
        };
        // Recovery routing runs before the scoped owner is selected. Keep the
        // same root preference across that handoff and every later readback.
        let _foreground = self
            .root
            .foreground_demand()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let budget = AdmissionRetryBudget::for_root(&attempt.game_session_id, self.root);
        let unavailable = || {
            AdmissionRefusal::Classified(
                FoundationProtocolError::ReconnectReconciliationUnavailable,
            )
        };
        let read_proof = async |proof: &VerifiedGameProof| {
            let store = FreshAdmissionStore::from_root(self.root.clone());
            budget
                .retry_unavailable(async || {
                    store
                        .match_reconnect_proof(
                            proof.session.session,
                            proof.session.character,
                            (proof.session.world, self.channel_id),
                            proof.session.generation,
                            crate::durability::fresh_admission::ReconnectProofDigestV1 {
                                digest: digest(attempt.recovery_material),
                                expires_at: proof.expires_at,
                            },
                            proof.key.key_id(),
                            budget.deadline,
                        )
                        .await
                        .map_err(|error| {
                            if error.is_holder_unavailable()
                                || matches!(
                                    error,
                                    crate::durability::DurabilityError::RootPassDeadlineExceeded
                                )
                            {
                                AdmissionRefusal::Unavailable
                            } else {
                                unavailable()
                            }
                        })
                })
                .await
                .map_err(|_| unavailable())?
                .filter(|(_, _, now)| *now >= proof.expires_at - VALIDITY_SECONDS)
                .ok_or_else(invalid_game_proof)
        };
        let reconcile_loss =
            async |proof: &VerifiedGameProof, signal: &mut Option<Arc<LossSignal>>| {
                let Some(publication) = signal.as_ref().and_then(|signal| signal.publication())
                else {
                    return Ok(None);
                };
                let updated = tokio::time::timeout_at(budget.deadline, async {
                    // The loss owner needs the holder while this Prepare waits.
                    self.root.without_holder_reservation(publication).await;
                    read_proof(proof).await
                })
                .await
                .map_err(|_| unavailable())??;
                // One physical transport can publish loss once for this generation.
                *signal = None;
                Ok::<_, AdmissionRefusal>(Some(updated))
            };
        let fast_status = if let Some(proof) = &fast_proof {
            let mut signal =
                transport_loss_signal(proof.session.session, proof.session.generation.get());
            let mut stored = read_proof(proof).await?;
            #[cfg(test)]
            super::super::listener::reconnect_checkpoint(
                super::super::listener::ReconnectCheckpoint::ProofRead,
            )
            .await;
            if stored.0 != GameSessionState::Terminal
                && let Some(updated) = reconcile_loss(proof, &mut signal).await?
            {
                stored = updated;
            }
            Some((proof, stored, signal))
        } else {
            None
        };
        if self.states.security_revocation_stream_enabled
            && !budget
                .retry_unavailable(async || {
                    self.root
                        .security_revocation_read_fresh_now()
                        .await
                        .map_err(|_| AdmissionRefusal::Unavailable)
                })
                .await?
        {
            return Err(if fast_proof.is_some() {
                AdmissionRefusal::Classified(
                    FoundationProtocolError::ReconnectReconciliationUnavailable,
                )
            } else {
                AdmissionRefusal::Rejected
            });
        }

        if !budget
            .retry_unavailable(async || {
                self.root
                    .connection_source_admitted(self.states.connection_source())
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)
            })
            .await?
        {
            return Err(if fast_proof.is_some() {
                AdmissionRefusal::Classified(FoundationProtocolError::ReconnectNotEligible)
            } else {
                AdmissionRefusal::Rejected
            });
        }

        if budget
            .retry_unavailable(async || {
                #[cfg(test)]
                if fast_proof.is_some() {
                    super::super::listener::reconnect_checkpoint(
                        super::super::listener::ReconnectCheckpoint::SecurityRead,
                    )
                    .await;
                }
                self.root
                    .security_session_revoked(attempt.game_session_id)
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)
            })
            .await?
        {
            return Err(if fast_proof.is_some() {
                AdmissionRefusal::Classified(FoundationProtocolError::ReconnectNotEligible)
            } else {
                AdmissionRefusal::Rejected
            });
        }
        if let Some((proof, mut stored, mut signal)) = fast_status {
            // Recheck after the awaited security reads. The initial exact proof
            // match is required before waiting on this owner's publication.
            if stored.0 != GameSessionState::Terminal
                && let Some(updated) = reconcile_loss(proof, &mut signal).await?
            {
                stored = updated;
            }
            let (state, grace, now) = stored;
            check_fast_session(state, grace, now)?;
        }
        if fast_proof.is_none()
            && let Some(admitted) = self.recover_activity_session(&budget, &attempt).await?
        {
            return Ok(admitted);
        }
        // Directory lookup selects an owner only. The original recovery owner
        // below still verifies the credential, exact lost epoch, transport,
        // current guards, attempt budget and generation before any mutation.
        let scoped =
            if let Some(registered) = self.activity_runtimes.connection(attempt.game_session_id) {
                self.resolve_runtime_view(registered)
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)?
            } else {
                None
            };
        let owner = scoped.as_ref().unwrap_or(self);
        let admitted = owner
            .resume_session_for_scope(attempt, fast_proof.as_ref())
            .await
            .map_err(|refusal| match (fast_proof.is_some(), refusal) {
                (true, AdmissionRefusal::Rejected) => {
                    AdmissionRefusal::Classified(FoundationProtocolError::ReconnectNotEligible)
                }
                (true, AdmissionRefusal::Unavailable) => AdmissionRefusal::Classified(
                    FoundationProtocolError::ReconnectReconciliationUnavailable,
                ),
                _ => refusal,
            })?;
        self.activity_runtimes
            .remember(admitted)
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        Ok(admitted)
    }

    async fn resume_session_for_scope(
        &self,
        attempt: connection::ResumeAttempt<'_>,
        fast_proof: Option<&VerifiedGameProof>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        // OPS-SAVE-2: no session begins while the node quiesces for its shutdown save.
        let Some(permit) = self.states.input_gate.enter().await else {
            return Err(AdmissionRefusal::Unavailable);
        };
        let mut input = Some(permit);
        // DEFLAKE-2: a step refused on a busy durability holder before the resume wrote
        // anything is repeated from fresh reads within the root recovery window.
        let budget = AdmissionRetryBudget::for_root(&attempt.game_session_id, self.root);
        // Read the committed receipt before any resume write. Its input
        // marker also resolves an ambiguous first-input acknowledgement.
        let candidate = if fast_proof.is_some() {
            None
        } else {
            budget
                .retry_unavailable(async || {
                    self.root
                        .house_transfer_recovery(attempt.game_session_id)
                        .await
                        .map_err(|_| AdmissionRefusal::Unavailable)
                })
                .await?
        };
        let retained_house_input = candidate
            .as_ref()
            .filter(|receipt| receipt.ack.session == *attempt.game_session_id.as_bytes())
            .map(|receipt| !receipt.started);
        // Only a recovery read that ran and found no receipt proves absence; a fast proof skips it.
        let no_house_transfer = fast_proof.is_none() && candidate.is_none();
        let transferred = match candidate {
            Some(candidate) => self.recover_transferred_house(candidate, &attempt).await?,
            None => None,
        };
        let recovered_transfer = transferred.is_some();
        let mut admitted = if let Some(admitted) = transferred {
            admitted
        } else {
            loop {
                let mut wrote = false;
                let resumed = self
                    .resume_lost(
                        &budget,
                        connection::ResumeAttempt {
                            game_session_id: attempt.game_session_id,
                            recovery_material: attempt.recovery_material,
                            transport: attempt.transport,
                            last_applied_server_sequence: attempt.last_applied_server_sequence,
                            supported_capabilities: attempt.supported_capabilities,
                        },
                        &mut wrote,
                        Some(&mut input),
                        fast_proof,
                    )
                    .await;
                match resumed {
                    Err(refusal) if !wrote && budget.retries_unavailable(refusal).await => {}
                    resumed => break resumed?,
                }
            }
        };
        if let Some(pending) = retained_house_input {
            admitted.continuity.house_input_pending = Some(pending);
        } else if no_house_transfer
            && admitted.item_fence.is_some_and(|fence| {
                matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
            })
        {
            // The recovery read proved absence. Carry that into the shared
            // input guard while preserving the separate native Instance check.
            admitted.continuity.house_input_pending = Some(false);
        } else if !recovered_transfer && admitted.continuity.house_input_pending.is_none() {
            // The admitted identity has no House destination receipt to acknowledge.
            admitted.continuity.house_input_pending = Some(false);
        }
        let mut finished = admitted;
        let finish = async {
            // NBGRANT: only the final spell repair was pending on this positioned actor.
            // Complete it under the new controller's current fence before making it playable;
            // other refused entry participants retain their own refusal and are never promoted.
            if self.repair_pending_spell_entry(finished).await {
                finished.first_entry = FirstEntryOutcome::Reconciled;
            }
            self.finish_resumed_session(finished, recovered_transfer)
                .await;
        };
        finish.await;
        admitted = finished;
        Ok(admitted)
    }

    pub(in crate::gameplay_transport) async fn finish_resumed_session(
        &self,
        admitted: AdmittedSession,
        recovered_house_transfer: bool,
    ) {
        if let Some(actor) = admitted.runtime_actor {
            // Finish the durable departure before rebuilding the resumed observations.
            let _ = self
                .resume_dawnport_departure(actor, admitted.game_session_id)
                .await;
        }
        // ATTACK-0 §3 Reconnect: only the target is cleared; the in-fight deadline is kept.
        if let Some(actor) = admitted.runtime_actor {
            self.states
                .attack
                .lock()
                .await
                .clear_target(actor, admitted.game_session_id);
        }
        // PREM-1b: a reconnect pulls Premium again before any Premium read, without waiting.
        if let Some(controller) = admitted.controller {
            self.admit_premium(controller.account_id, admitted.game_session_id);
        }
        if let Some(actor) = admitted.runtime_actor
            && let Some(fence) = admitted.item_fence
            && self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .and_then(|native| native.training_formula())
                .is_some()
            // An unrelated spell on the lane does not hold the login: the owner clock
            // refreshes the loyalty again on its next pass.
            && let Ok(permit) =
                super::super::with_fresh_command_window(self.spell_lane_permit()).await
        {
            let budget = AdmissionRetryBudget::for_command(self.root);
            let _ = budget
                .retry_unavailable(async || {
                    Box::pin(self.refresh_combat_loyalty(
                        &permit,
                        actor,
                        admitted.game_session_id,
                        Some(fence),
                    ))
                    .await
                })
                .await;
        }
        // Native House recovery already restored its views and retained clocks.
        if recovered_house_transfer {
            return;
        }
        let actual_house = if let Some(actor) = admitted.runtime_actor {
            self.runtime
                .lock()
                .await
                .house_actor_state(actor, admitted.game_session_id)
                .is_ok()
        } else {
            false
        };
        if actual_house {
            // CompleteReconnect has already committed and removed its lost
            // entry. Match ordinary optional observation refresh: missing
            // data cannot discard that current resumed controller.
            let _ = self.restore_house_admission_views(&admitted, None).await;
            self.publish_resumed_house_clues(&admitted).await;
        } else {
            Box::pin(super::super::store::recover_at_login(self, admitted)).await;
            self.admit_quest_session(&admitted).await;
            self.finish_recovered_terrain_use(&admitted).await;
        }
    }
}

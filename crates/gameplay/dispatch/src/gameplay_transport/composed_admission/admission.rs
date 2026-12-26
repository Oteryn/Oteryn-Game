use super::super::capabilities::SelectedCapabilities;
use super::*;
use crate::durability::fresh_admission_composition::ObservedFreshAdmission;
use crate::gameplay_transport::connection::{refuse_permanently, settle_admission_step};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use oteryn_protocol_oteryn::channel_switch::{SwitchLock, SwitchStatus};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn admit_fresh_session(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        use AdmissionRefusal::{Classified, Rejected, Unavailable};
        use FoundationProtocolError as N8;
        // OPS-SAVE-2: no session begins while the node quiesces for its shutdown save.
        let Some(_permit) = self.states.input_gate.enter().await else {
            return Err(Unavailable);
        };
        // Not while the saves are late, nor after three of them lost play in a short time.
        if !self.accepts_sessions() {
            return Err(Unavailable);
        }
        let malformed = Classified(N8::AdmissionGrantMalformed);
        let token = std::str::from_utf8(attempt.admission_material).map_err(|_| malformed)?;
        // Untrusted selector only; verification below checks the same token.
        let signing_key_id = fresh_grant_signing_key_id(token).ok_or(malformed)?;
        // A forged grant costs no database read while this node knows the key. Without a young
        // answer the reads below come first: the key id is not authenticated, and asking
        // Platform about it would let anyone spend evidence slots without a known character.
        if let Some(public_key) = self.evidence.young_trust_key(&signing_key_id) {
            let now = unix_seconds().ok_or(Unavailable)?;
            check_fresh_grant_alone_v1(token, now, public_key).map_err(fresh_grant_refusal)?;
        }
        let character_id = domain::CharacterId::from_bytes(*attempt.character_id.as_bytes())
            .map_err(|_| malformed)?;
        // Every durable pass shares the single, non-blocking durability holder, so a
        // concurrent pass (another attempt, or the node's background work) fails a
        // pass at once with nothing written. Such a busy holder is retried within the
        // root recovery window, with a per-attempt backoff so concurrent attempts do not
        // stay in lockstep.
        let foreground = self.root.foreground_demand().map_err(|_| Unavailable)?;
        // The boot or maintenance pass can still have the single holder. Wait for the
        // actual Character pass before starting the evidence/commit retry budget.
        let character_read_started = tokio::time::Instant::now();
        let mut read = self
            .root
            .read_current_character_when_ready(self.character, character_id)
            .await;
        if let Err(CharacterAuthorityError::Unavailable(error)) = &read
            && error.is_holder_unavailable()
        {
            return Err(AdmissionRefusal::PostgresHolderUnavailable {
                waited: character_read_started.elapsed(),
            });
        }
        let mut budget = AdmissionRetryBudget::for_root(&attempt.game_session_id, self.root);
        #[cfg(test)]
        let _ = super::super::FIRST_ADMISSION_DEADLINE.try_with(|deadline| {
            if let Some(deadline) = deadline.take() {
                let _ = deadline.send(budget.deadline);
            }
        });
        let record = loop {
            match read {
                Ok(record) => break record,
                Err(CharacterAuthorityError::Unavailable(error)) => {
                    if let Some(reason) = error.permanent_reason() {
                        return Err(refuse_permanently("character_read", reason));
                    }
                    if !budget.retries_unavailable(Unavailable).await {
                        return Err(Unavailable);
                    }
                }
                Err(_) => return Err(Rejected),
            }
            read = self
                .root
                .read_current_character(self.character, character_id)
                .await;
        };
        // The grant is unauthenticated here. A wrong-world character gets the same
        // silent rejection as a missing character.
        if record.world_id.as_bytes() != self.world_id.as_bytes() {
            return Err(Rejected);
        }
        // A banned address, and an address nobody can judge, get the same silent answer. The
        // commit decides it again.
        if !budget
            .retry_unavailable(async || {
                settle_admission_step(
                    self.root
                        .connection_source_admitted(self.states.connection_source())
                        .await,
                )
            })
            .await?
            .map_err(|reason| refuse_permanently("ip_ban", reason))?
        {
            return Err(Rejected);
        }
        // This read follows another durable pass, which may retire the holder.
        // Resolve the ban from current truth within the same admission budget;
        // transient holder absence is not an authenticated grant verdict.
        // A character that is only namelocked goes on: the check behind the
        // verified grant refuses it with its own authenticated answer, and the
        // commit refuses it again.
        if budget
            .retry_unavailable(async || {
                if let Err(error) = self.root.await_ready().await {
                    return settle_admission_step(Err(error));
                }
                settle_admission_step(
                    self.root
                        .staff_admission_banned_beyond_namelock(
                            self.character,
                            record.account_id,
                            character_id,
                        )
                        .await,
                )
            })
            .await?
            .map_err(|reason| refuse_permanently("staff_ban", reason))?
        {
            return Err(Rejected);
        }
        let subject = FreshAdmissionSubject {
            account_id: canonical_uuid(record.account_id.as_bytes()),
            character_id: attempt.character_id,
            world_id: self.world_id,
            channel_id: self.channel_id,
            signing_key_id,
        };
        // A concurrent attempt for the same account (for example the same grant on a second
        // socket) may refresh the owner evidence between this attempt's publication,
        // composition and commit, leaving it stale. Such a round is retried from fresh
        // evidence, bounded; the grant replay key still admits at most one GameSession.
        let mut premium_entry = None;
        let mut name = None;
        let mut evidence_holder_wait = None;
        let mut place = None;
        let (request, reservation, mut source) = loop {
            // D4: the five-second source-age bound requires evidence fetched for
            // this attempt; S2 custody retains it and the composition decides.
            let composed = match self
                .evidence
                .compose_fresh_admission(self.root, self.character, self.holder, &subject)
                .await
            {
                Ok(composed) => composed,
                Err(error) if error.holder_busy() => {
                    let started =
                        evidence_holder_wait.get_or_insert_with(tokio::time::Instant::now);
                    if !budget.retries_holder_until_deadline().await {
                        return Err(AdmissionRefusal::PostgresHolderUnavailable {
                            waited: started.elapsed(),
                        });
                    }
                    continue;
                }
                Err(_) => {
                    evidence_holder_wait = None;
                    if !budget.retries_unavailable(Unavailable).await {
                        return Err(Unavailable);
                    }
                    continue;
                }
            };
            evidence_holder_wait = None;
            let ObservedFreshAdmission::Composed(composition) = composed else {
                if !budget.retries_stale().await {
                    return Err(Unavailable);
                }
                continue;
            };
            let composition = *composition;
            let now = unix_seconds().ok_or(Unavailable)?;
            let facts = verify_fresh_grant_durability_v1(
                token,
                now,
                &FreshDurabilityTrustContext::from_owning_source(&composition),
                &FreshDurabilityCurrentAuthorityV1::from_owning_source(&composition),
            )
            .map_err(fresh_grant_refusal)?;
            if budget
                .retry_unavailable(async || {
                    settle_admission_step(
                        self.root
                            .character_namelocked(self.character, character_id)
                            .await,
                    )
                })
                .await?
                .map_err(|reason| refuse_permanently("namelock", reason))?
            {
                return Err(Classified(N8::AdmissionCharacterNameLocked));
            }
            let authorization = FreshAdmissionCommitAuthorizationV1::new(
                &facts,
                attempt.game_session_id,
                attempt.transport,
                &composition,
                now,
            )
            .map_err(|_| Rejected)?;
            let transition =
                FreshAdmissionClaimTransitionV1::prepare(&composition, &authorization, now)
                    .map_err(|_| Rejected)?;
            // PREMCHAN: the grant now authenticates this account and destination. A voluntary
            // transfer enters through this same fresh-admission boundary (GAME-CHANNEL-01 §7).
            // Refuse before any player reservation, nonce consumption or session/lease write.
            if self.premium_only && premium_entry.is_none() {
                premium_entry = self
                    .begin_premium_channel_entry(
                        *record.account_id.as_bytes(),
                        attempt.game_session_id,
                    )
                    .await?;
            }
            // ADMIT0 §4 / FND-04A §7 step 14: only now, after grant authentication and the
            // safe ownership/world classification, may a missing requirement be revealed.
            // The binding is this composition's independently resolved observation; the
            // commit below rechecks it under the deciding transaction's locks. Refusing here
            // precedes capacity reservation and the durable commit: no nonce is consumed.
            let (scope, generation, policy) = composition.runtime_capability_binding();
            if !self
                .required_capabilities
                .matches_current(scope, generation, policy)
            {
                return Err(Rejected);
            }
            let capabilities = self
                .required_capabilities
                .authenticate_support(attempt.supported_capabilities)
                .map_err(|error| match error {
                    world_required_capabilities::SessionCapabilityError::MissingSupport(_) => {
                        Classified(N8::AdmissionCapabilityRequired)
                    }
                    _ => Unavailable,
                })?;
            // A client that cannot offer the in-game vocation choice would strand a Character that
            // has no other way to get one. Clients with the capability cost no read here.
            if !attempt.supported_capabilities.contains(
                &oteryn_protocol_oteryn::tutorial_vocation::CAPABILITY_TUTORIAL_VOCATION_V1,
            ) && budget
                .retry_unavailable(async || {
                    settle_admission_step(
                        self.root
                            .vocation_choice_pending(
                                *attempt.character_id.as_bytes(),
                                *self.world_id.as_bytes(),
                            )
                            .await,
                    )
                })
                .await?
                .map_err(|reason| refuse_permanently("vocation_choice", reason))?
            {
                return Err(Classified(N8::AdmissionCapabilityRequired));
            }
            // LOOP-MAP-1: initialize selection and home-spawn factors before a player is admitted.
            // Its epoch pass takes the shared holder too, so a busy holder is retried (DEFLAKE-3);
            // stored World pins that this node can never match are refused at once.
            self.admit_cyclopedia_respawn(&budget).await?;
            let mut flow = FreshAdmissionDurabilityFlowV1::begin(authorization, transition)
                .map_err(|_| Rejected)?;
            let mut prepared = PreparedRequest(None);
            flow.submit(&mut prepared).map_err(|_| Rejected)?;
            let request = prepared.0.ok_or(Unavailable)?;
            // The warm-up and other owner reads may have crossed expiry. Read PREM-1 again
            // at the entry decision; a retry must never reuse a previous open gate.
            if self.premium_only
                && self
                    .premium_gate(*record.account_id.as_bytes())
                    .await
                    .require()
                    .is_err()
            {
                return Err(AdmissionRefusal::PremiumRequired(
                    oteryn_protocol_oteryn::premium_refusal::PremiumTriggerKind::PremiumOnlyChannel,
                ));
            }
            if budget
                .retry_unavailable(async || {
                    settle_admission_step(
                        self.root
                            .read_channel_full(
                                *attempt.character_id.as_bytes(),
                                *self.world_id.as_bytes(),
                                *self.channel_id.as_bytes(),
                            )
                            .await,
                    )
                })
                .await?
                .map_err(|reason| refuse_permanently("channel_capacity", reason))?
            {
                return Err(AdmissionRefusal::ChannelSwitch(SwitchStatus {
                    lock: SwitchLock::ChannelFull,
                    cooldown_left_ms: 0,
                }));
            }
            // The named spatial codec requires the observer's own name. Capture
            // this presentation fact after authenticating the grant, before
            // another pass can block publication of an already committed join.
            if name.is_none()
                && attempt.supported_capabilities.contains(
                    &oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
                )
            {
                name = self
                    .root
                    .read_character_chat_name(self.character, character_id)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|name| {
                        oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(name.as_str())
                            .ok()
                    });
            }
            // Nothing else brings a result of this player into memory between the commit and
            // the runtime player below.
            if place.is_none() {
                let started = tokio::time::Instant::now();
                let taken = self.root.player_place(
                    *record.account_id.as_bytes(),
                    *attempt.character_id.as_bytes(),
                    budget.deadline,
                );
                place =
                    Some(
                        taken
                            .await
                            .map_err(|_| AdmissionRefusal::PostgresHolderUnavailable {
                                waited: started.elapsed(),
                            })?,
                    );
            }
            // Capacity is reserved only after every semantic/authentication check,
            // but before the durable GameSession mutation. M+1 therefore rejects
            // without creating a playable/committed session.
            // A busy holder on the assignment read reserves nothing: retry the round.
            let reservation = match self
                .reserve_runtime_player(
                    attempt.game_session_id,
                    <sha2::Sha256 as sha2::Digest>::digest(attempt.admission_material).into(),
                    *record.account_id.as_bytes(),
                    budget.deadline,
                )
                .await
            {
                Ok(reservation) => reservation,
                Err(refusal) => {
                    if budget.retries_unavailable(refusal).await {
                        continue;
                    }
                    return Err(refusal);
                }
            };
            let source_fence = request
                .operation()
                .authorization
                .initial_commit()
                .ok()
                .and_then(|commit| {
                    Some(CurrentCharacterItemFence {
                        character_id,
                        game_session_id: commit.game_session_id(),
                        connection_generation: commit.connection_generation(),
                        character_lease_generation: commit.character_lease_generation(),
                        runtime_scope: RuntimeScopeRefV1::channel(
                            commit.world_id(),
                            commit.channel_id(),
                        ),
                        scope_ownership_generation: ScopeOwnershipGeneration::new(
                            commit.scope_ownership_generation(),
                        )
                        .ok()?,
                    })
                });
            let selected_capabilities =
                connection::join_recovery::fresh_selection().unwrap_or(SelectedCapabilities::NONE);
            let source = AdmittedSession {
                game_session_id: attempt.game_session_id,
                world_id: self.world_id,
                channel_id: self.channel_id,
                runtime_actor: None,
                first_entry: FirstEntryOutcome::RefusedUnavailable,
                controller: Some(ControllerBinding {
                    transport: attempt.transport,
                    account_id: *record.account_id.as_bytes(),
                }),
                continuity: SessionContinuity {
                    selected_capabilities,
                    achievement_notice_revision: selected_capabilities.contains(
                        oteryn_protocol_oteryn::achievement_notices::CAPABILITY_ACHIEVEMENT_NOTICES_V1,
                    ).then_some(0),
                    // A fresh login has no House destination receipt to acknowledge.
                    house_input_pending: Some(false),
                    ..SessionContinuity::FRESH
                },
                item_fence: source_fence,
            };
            connection::join_recovery::retain_join(
                source,
                connection::join_recovery::JoinAction::Fresh {
                    request: Box::new(request.clone()),
                    reservation,
                    channel_entry_started: false,
                },
            );
            #[cfg(test)]
            if let Ok(barrier) = FRESH_COMMIT_START_BARRIER.try_with(std::sync::Arc::clone) {
                let first = barrier
                    .prepared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace((composition.clone(), request.clone()))
                    .is_none();
                if first {
                    barrier.ready.notify_one();
                    barrier.proceed.notified().await;
                }
            }
            let account = *record.account_id.as_bytes();
            let check = self
                .channel_entry_check(account, capabilities.current_check())
                .with_connection_source(self.states.connection_source());
            let commit = self.root.commit_composed_fresh_admission_checked(
                self.character,
                self.holder,
                &composition,
                &request,
                check.clone(),
            );
            #[cfg(test)]
            let commit = async {
                if FRESH_COMMIT_START_BARRIER
                    .try_with(|barrier| {
                        barrier
                            .unavailable_once
                            .swap(false, std::sync::atomic::Ordering::Relaxed)
                    })
                    .unwrap_or(false)
                {
                    return Err(crate::durability::DurabilityError::RootNotReady);
                }
                commit.await
            };
            let outcome = commit.await;
            #[cfg(test)]
            let outcome = if matches!(outcome, Ok(FreshAdmissionDurableOutcomeV1::Committed(_)))
                && let Ok(barrier) = FRESH_COMMIT_ACK_BARRIER.try_with(std::sync::Arc::clone)
            {
                barrier.0.notify_one();
                barrier.1.notified().await;
                Ok(FreshAdmissionDurableOutcomeV1::AmbiguousOrUnavailable)
            } else {
                outcome
            };
            match outcome {
                Ok(
                    FreshAdmissionDurableOutcomeV1::Committed(_)
                    | FreshAdmissionDurableOutcomeV1::ExistingCommitted(_),
                ) => {}
                Ok(FreshAdmissionDurableOutcomeV1::RejectedPremiumRequired(trigger)) => {
                    self.rollback_runtime_player(reservation).await?;
                    connection::join_recovery::clear_join();
                    return Err(AdmissionRefusal::PremiumRequired(trigger));
                }
                Ok(FreshAdmissionDurableOutcomeV1::RejectedChannelSwitch(status)) => {
                    self.rollback_runtime_player(reservation).await?;
                    connection::join_recovery::clear_join();
                    return Err(AdmissionRefusal::ChannelSwitch(status));
                }
                // The owner evidence moved after composition: proven noncommit.
                Ok(FreshAdmissionDurableOutcomeV1::RejectedStaleAuthority)
                    if budget.stale_rounds < FRESH_ADMISSION_ROUNDS =>
                {
                    self.rollback_runtime_player(reservation).await?;
                    connection::join_recovery::clear_join();
                    if budget.retries_stale().await {
                        continue;
                    }
                    return Err(AdmissionRefusal::Unavailable);
                }
                // N8: proven noncommits FND-04A names a row for.
                Ok(
                    outcome @ (FreshAdmissionDurableOutcomeV1::RejectedReplayConflict
                    | FreshAdmissionDurableOutcomeV1::RejectedIncumbent
                    | FreshAdmissionDurableOutcomeV1::RejectedStaleAuthority),
                ) => {
                    self.rollback_runtime_player(reservation).await?;
                    connection::join_recovery::clear_join();
                    return Err(Classified(match outcome {
                        FreshAdmissionDurableOutcomeV1::RejectedReplayConflict => {
                            N8::AdmissionGrantReplayed
                        }
                        FreshAdmissionDurableOutcomeV1::RejectedIncumbent => {
                            N8::AdmissionIncumbentProtected
                        }
                        _ => N8::AdmissionGrantRuntimeGenerationStale,
                    }));
                }
                Ok(FreshAdmissionDurableOutcomeV1::RejectedNamelock) => {
                    self.rollback_runtime_player(reservation).await?;
                    connection::join_recovery::clear_join();
                    return Err(Classified(N8::AdmissionCharacterNameLocked));
                }
                // The commit may have landed with its acknowledgement lost: keep
                // the exact operation and reconcile it until the outcome is proven.
                Ok(FreshAdmissionDurableOutcomeV1::AmbiguousOrUnavailable) | Err(_) => {
                    match self
                        .reconcile_fresh(attempt.game_session_id, attempt.transport, async || {
                            self.root
                                .reconcile_composed_fresh_admission(
                                    self.character,
                                    self.holder,
                                    &composition,
                                    &request,
                                    check.clone(),
                                )
                                .await
                        })
                        .await
                    {
                        ReconciliationDisposition::Committed => {}
                        ReconciliationDisposition::DefinitelyNotCurrent(refusal) => {
                            self.rollback_runtime_player(reservation).await?;
                            connection::join_recovery::clear_join();
                            // No receipt under the admission locks proves noncommit (for
                            // example a commit refused on a busy holder): retry the round;
                            // the grant replay key still admits at most one GameSession.
                            if budget.retries_unavailable(refusal).await {
                                continue;
                            }
                            return Err(refusal);
                        }
                        ReconciliationDisposition::DurableNotOwned => {
                            // The GameSession is durable but no longer owned by
                            // this socket; that does not prove it terminal. Keep
                            // its slot reserved rather than free durable capacity.
                            return Err(Rejected);
                        }
                        ReconciliationDisposition::Unknown => {
                            // Fail closed. Do not fabricate actor authority and do not
                            // free a slot whose GameSession may already be durable.
                            return Err(Unavailable);
                        }
                    }
                }
                Ok(_) => {
                    self.rollback_runtime_player(reservation).await?;
                    connection::join_recovery::clear_join();
                    return Err(Rejected);
                }
            }
            connection::join_recovery::retain_committed_session(source);
            break (request, reservation, source);
        };
        let actor = self.commit_runtime_player(reservation).await?;
        source.runtime_actor = Some(actor);
        connection::join_recovery::retain_committed_session(source);
        drop(place);
        if let Some(name) = name {
            connection::join_recovery::retain_join_name(actor, name);
        }
        let finish = async {
            // Q16: preserve the source and any exact destination transaction even
            // when neither the restore nor its fallback can read the holder.
            let restore = async {
                match self
                    .restore_fresh_house(attempt, actor, *record.account_id.as_bytes(), &request)
                    .await
                {
                    Ok(restored) => Ok(restored),
                    Err(refusal) => {
                        let source = self
                            .refused_fresh_house_source(
                                attempt,
                                actor,
                                *record.account_id.as_bytes(),
                            )
                            .await
                            .ok_or(refusal)?;
                        connection::join_recovery::retain_entry_refusal(
                            "restore_fresh_house",
                            format_args!("{refusal:?}"),
                        );
                        Ok(Some(source))
                    }
                }
            };
            let restored_house = match restore.await {
                Ok(restored) => restored,
                Err(refusal) if crate::durability::holder_deadline().is_some() => {
                    operator_event(&format!(
                        "event=join_preparation_refused cause=restore_house_{}",
                        match refusal {
                            AdmissionRefusal::Unavailable => "unavailable",
                            AdmissionRefusal::Rejected => "rejected",
                            _ => "refused",
                        }
                    ));
                    connection::join_recovery::require_join_recovery();
                    return Ok(source);
                }
                Err(refusal) => return Err(refusal),
            };
            if let Some(admitted) = restored_house {
                // A fresh admission restored into a House is a login too.
                if let Ok(target) =
                    oteryn_protocol_oteryn::CharacterId::decode(character_id.as_bytes())
                {
                    self.vip_presence_publish_target(target, Some(admitted.game_session_id))
                        .await;
                }
                // Publish the committed session of a fresh admission restored
                // into a House; the Channel entry below publishes its own.
                connection::join_optional_stage(async {
                    if let Ok(target) =
                        oteryn_protocol_oteryn::CharacterId::decode(character_id.as_bytes())
                    {
                        self.vip_presence_publish_target(target, Some(admitted.game_session_id))
                            .await;
                    }
                })
                .await;
                self.admit_premium(*record.account_id.as_bytes(), admitted.game_session_id);
                if admitted.game_session_id != attempt.game_session_id {
                    self.release_premium(*record.account_id.as_bytes(), attempt.game_session_id);
                }
                if let Some(entry) = premium_entry {
                    entry.retain();
                }
                if admitted.game_session_id == attempt.game_session_id {
                    self.admit_promotion(admitted.game_session_id, admitted.item_fence)
                        .await?;
                    self.refresh_login_titles(character_id, admitted.item_fence)
                        .await;
                }
                return Ok(admitted);
            }
            self.admit_premium(*record.account_id.as_bytes(), attempt.game_session_id);
            if let Some(entry) = premium_entry {
                entry.retain();
            }
            connection::join_recovery::retain_channel_entry_started();
            let admitted = self.finish_channel_entry(source, &request).await?;
            connection::join_recovery::retain_committed_session(admitted);
            self.admit_promotion(admitted.game_session_id, admitted.item_fence)
                .await?;
            tokio::join!(
                self.refresh_login_titles(character_id, admitted.item_fence),
                connection::join_optional_stage(async {
                    if let Ok(target) =
                        oteryn_protocol_oteryn::CharacterId::decode(character_id.as_bytes())
                    {
                        self.vip_presence_publish_target(target, Some(admitted.game_session_id))
                            .await;
                    }
                })
            );
            Ok(admitted)
        };
        let admitted = finish.await?;
        connection::join_recovery::retain_holder_preference(foreground);
        Ok(admitted)
    }

    pub(in crate::gameplay_transport) async fn finish_channel_entry(
        &self,
        source: AdmittedSession,
        request: &FreshAdmissionCommitRequestV1,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        use AdmissionRefusal::Unavailable;
        let actor = source.runtime_actor.ok_or(Unavailable)?;
        let controller = source.controller.ok_or(Unavailable)?;
        let character_id = source.item_fence.ok_or(Unavailable)?.character_id;
        Box::pin(super::super::store::recover_at_login(self, source)).await;
        // #935: only after both COMMITs, revalidate current authority and let
        // the Channel owner write the first-entry position. A failure here
        // writes nothing and fabricates no rollback: the committed actor stays
        // unpositioned and is not input-eligible.
        // Every refusal before the Channel-owner write is a read of current authority or data
        // through the single ready-only holder, which a concurrent pass (another session's
        // release or tick) can briefly hold; the attempt wrote no runtime state, so it is
        // repeated from fresh reads, bounded, before the actor is left unpositioned.
        // NODEBOOT-1: the committed actor's entry steps share a window of their own, from the
        // commit, and a busy holder is retried under it; stale authority keeps its round bound.
        let mut budget = AdmissionRetryBudget::for_root(&source.game_session_id, self.root);
        let (first_entry, item_fence, decided) = self
            .enter_committed_actor(
                &budget,
                request,
                source.game_session_id,
                controller.transport,
                actor,
            )
            .await;
        if first_entry == FirstEntryOutcome::RefusedUnavailable {
            connection::join_recovery::retain_primary_entry_refusal();
        }
        #[cfg(test)]
        if std::env::var_os("OTERYN_SEAM_SPELL_MANIFEST").is_some() {
            eprintln!("SEAM_EVIDENCE spell_first_entry outcome={first_entry:?}");
        }
        let mut admitted = AdmittedSession {
            first_entry,
            continuity: SessionContinuity {
                house_input_pending: Some(false),
                ..source.continuity
            },
            item_fence,
            ..source
        };
        self.states.command_ingress.admit(admitted.game_session_id);
        // A retained position also identifies progression exhaustion after placement.
        let positioned = decided.is_some();
        if matches!(
            first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ) {
            budget = budget.for_post_entry();
        }
        // Hazard, arrival and training share the post-entry recovery window.
        if matches!(
            admitted.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ) && budget
            .retry_unavailable(async || self.admit_hazard_once(admitted).await)
            .await
            .is_err()
        {
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
        }
        // DEATH-2b: a pending respawn that is not placed and consumed leaves the actor
        // input-ineligible, its pending row intact for the next admission.
        if matches!(
            admitted.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ) {
            let settled = self
                .consume_admitted_newhaven_arrival(
                    &budget,
                    admitted.game_session_id,
                    actor,
                    decided.as_ref(),
                )
                .await;
            admitted.first_entry = respawned_first_entry(admitted.first_entry, settled);
        }
        if writes_after_progression(positioned, admitted.first_entry) {
            let trained = admitted.first_entry;
            loop {
                self.admit_loop_training(&mut admitted).await;
                if admitted.first_entry != FirstEntryOutcome::RefusedUnavailable
                    || !retries_training_after(trained)
                    || !budget.retries_unavailable(Unavailable).await
                {
                    break;
                }
                admitted.first_entry = trained;
            }
            if writes_after_progression(positioned, admitted.first_entry)
                && self.admit_prey_or_defer(admitted).await.is_err()
            {
                admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            }
        }
        if writes_after_progression(positioned, admitted.first_entry) {
            self.admit_quest_session(&admitted).await;
        }
        // CHARM-WIRE-1: snapshot CHARM-3 assignments before the session becomes input-eligible.
        // The runtime actor/session check on installation fences the snapshot against a replaced
        // session; a failed durable read leaves Charm evaluation unavailable (fail closed).
        if writes_after_progression(positioned, admitted.first_entry)
            && let Ok(state) = self
                .root
                .read_character_charm_state(self.character, character_id)
                .await
        {
            let state = crate::durability::charm_state::CombatCharmState::new(character_id, state);
            let runtime = self.runtime.lock().await;
            self.states.spell_states.lock().await.install_charm_state(
                &runtime,
                actor,
                admitted.game_session_id,
                state,
            );
        }
        // Login is the repair path for characters created before automatic acquisition and for
        // an earlier level-up whose durable projection could not be written.
        // Both are reads or an idempotent fenced write through the shared holder, so a busy
        // holder is retried within the attempt's window rather than refusing it (DEFLAKE-3).
        if writes_after_progression(positioned, admitted.first_entry) {
            if matches!(
                admitted.first_entry,
                FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
            ) {
                connection::join_recovery::retain_committed_session(AdmittedSession {
                    first_entry: FirstEntryOutcome::AwaitingSpellRepair,
                    ..admitted
                });
            }
            #[cfg(test)]
            if let Ok(barrier) = FRESH_SPELL_ADMISSION_BARRIER.try_with(std::sync::Arc::clone) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            // LIVEJOIN-1: the entry steps above share one window from the commit, and on a busy
            // root they can spend all of it before this final step starts, leaving a committed,
            // positioned actor unplayable. Like the other foreground lifecycle owners, the final
            // spell repair takes its own window with foreground preference over background passes.
            let spell_budget =
                AdmissionRetryBudget::for_foreground_root(&admitted.game_session_id, self.root)
                    .unwrap_or_else(|_| {
                        AdmissionRetryBudget::for_root(&admitted.game_session_id, self.root)
                    });
            let Ok(loaded) = spell_budget
                .retry_unavailable(async || {
                    match load_character_cast_facts(self.root, self.character, character_id).await {
                        CastFactsLoad::Ready {
                            facts,
                            character_revision,
                        } => Ok(Some((facts, character_revision))),
                        CastFactsLoad::NoVocation { .. } => Ok(None),
                        CastFactsLoad::Unavailable => Err(Unavailable),
                    }
                })
                .await
            else {
                // COMMIT already owns this identity. A refusal here would hide it from
                // the listener's control-loss lifecycle. Acknowledge it with the same
                // input-ineligible outcome as the other unavailable entry participants.
                operator_event("event=fresh_admission_pending phase=spell_facts");
                if matches!(
                    admitted.first_entry,
                    FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                ) {
                    admitted.first_entry = FirstEntryOutcome::AwaitingSpellRepair;
                }
                return Ok(admitted);
            };
            let Some((facts, character_revision)) = loaded else {
                return Ok(admitted);
            };
            if spell_budget
                .retry_unavailable(async || {
                    if self
                        .reconcile_automatic_spells(
                            character_id,
                            admitted.game_session_id,
                            character_revision,
                            facts.level,
                            facts.vocation,
                        )
                        .await
                    {
                        Ok(())
                    } else {
                        Err(Unavailable)
                    }
                })
                .await
                .is_err()
            {
                operator_event("event=fresh_admission_pending phase=automatic_spells");
                if matches!(
                    admitted.first_entry,
                    FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                ) {
                    admitted.first_entry = FirstEntryOutcome::AwaitingSpellRepair;
                }
            }
            // The first cast must not wait for the read of its caster.
            if self.casts_from_memory() {
                self.states
                    .owner_copies
                    .expect_casts(admitted.game_session_id);
            }
        }
        Ok(admitted)
    }

    /// Reserve against the active runtime's capacity queue after grant authentication.
    async fn reserve_runtime_player(
        &self,
        game_session_id: GameSessionId,
        queue_key: [u8; 32],
        account: [u8; 16],
        deadline: tokio::time::Instant,
    ) -> Result<PlayerActorReservation, AdmissionRefusal> {
        self.reserve_precondition().await?;
        let premium = if !self.premium_only && self.premium_coordinator.is_some() {
            {
                let mut runtime = self.runtime.lock().await;
                if let Some(reservation) = self
                    .states
                    .admission_queue
                    .lock()
                    .map_err(|_| AdmissionRefusal::Unavailable)?
                    .try_reserve_unqueued(
                        &mut runtime,
                        game_session_id,
                        std::time::Instant::now(),
                    )?
                {
                    return Ok(reservation);
                }
            }
            let premium = self
                .queue_premium_current(account, game_session_id, deadline)
                .await;
            if tokio::time::Instant::now() >= deadline {
                return Err(AdmissionRefusal::Unavailable);
            }
            self.reserve_precondition().await?;
            premium
        } else {
            // A Premium-only channel has already checked entitlement for this attempt.
            self.premium_only
        };

        let mut runtime = self.runtime.lock().await;
        self.states
            .admission_queue
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?
            .reserve(
                &mut runtime,
                game_session_id,
                queue_key,
                premium,
                std::time::Instant::now(),
            )
    }

    /// The current assignment still names this node incarnation and matches
    /// the exact committed assignment this runtime was composed from.
    pub(in crate::gameplay_transport) async fn reserve_precondition(
        &self,
    ) -> Result<(), AdmissionRefusal> {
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

    /// The same comparison for a first entry, from a read connection. The admission commit
    /// proved the assignment under its locks, and every later write proves it again.
    pub(super) async fn observed_assignment_precondition(
        &self,
    ) -> Result<bool, crate::durability::runtime_scope_assignment::AssignmentError> {
        let scope = RuntimeScopeRefV1::channel(self.world_id, self.channel_id);
        let assignment = self.root.observe_runtime_scope_assignment(scope).await?;
        Ok(self.assignment_is_current(assignment).await)
    }

    async fn assignment_is_current(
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

    /// Commit the reserved actor of a fresh admission. S15a: the commit starts Crystal's login
    /// protection on the owner clock (`protocolgame.cpp:834` sets `lastLoad` on login), so
    /// monsters skip the new player for `loginProtectionPeriod` (10 s, `config.lua.dist:61`).
    pub(in crate::gameplay_transport) async fn commit_runtime_player(
        &self,
        reservation: PlayerActorReservation,
    ) -> Result<ExactActorRef, AdmissionRefusal> {
        let mut runtime = self.runtime.lock().await;
        let now = self.owner_now().get();
        let actor = runtime
            .commit_fresh_session_at(reservation, now)
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        drop(runtime);
        log_monster_target_protection_start("fresh_login", now);
        Ok(actor)
    }

    pub(in crate::gameplay_transport) async fn rollback_runtime_player(
        &self,
        reservation: PlayerActorReservation,
    ) -> Result<(), AdmissionRefusal> {
        self.runtime
            .lock()
            .await
            .rollback_definitely_uncommitted(reservation)
            .map_err(|_| AdmissionRefusal::Unavailable)
    }

    /// Committed proves the exact current session belongs to this socket.
    /// Absent, conflict and rejected owner checks prove noncommit. A
    /// committed receipt whose session this socket no longer owns is durable,
    /// so its reservation is kept. Repeated read failures remain unknown.
    pub(in crate::gameplay_transport) async fn reconcile_fresh(
        &self,
        game_session_id: GameSessionId,
        transport: AuthenticatedTransportRefV1,
        read: impl AsyncFn() -> Result<FreshReconciliation, crate::durability::DurabilityError>,
    ) -> ReconciliationDisposition {
        let budget = AdmissionRetryBudget::for_root(&game_session_id, self.root);
        let mut storage_failures = 0;
        loop {
            match read().await {
                Ok(FreshReconciliation::Committed(snapshot)) => {
                    return if owns_fresh_session(
                        snapshot.current_session,
                        game_session_id,
                        transport,
                    ) {
                        ReconciliationDisposition::Committed
                    } else {
                        ReconciliationDisposition::DurableNotOwned
                    };
                }
                Ok(FreshReconciliation::Absent) => {
                    return ReconciliationDisposition::DefinitelyNotCurrent(
                        AdmissionRefusal::Unavailable,
                    );
                }
                Ok(FreshReconciliation::Conflict) => {
                    return ReconciliationDisposition::DefinitelyNotCurrent(
                        AdmissionRefusal::Classified(
                            FoundationProtocolError::AdmissionGrantReplayed,
                        ),
                    );
                }
                Ok(FreshReconciliation::RejectedStaleAuthority) => {
                    return ReconciliationDisposition::DefinitelyNotCurrent(
                        AdmissionRefusal::Unavailable,
                    );
                }
                Ok(FreshReconciliation::RejectedPremiumRequired(trigger)) => {
                    return ReconciliationDisposition::DefinitelyNotCurrent(
                        AdmissionRefusal::PremiumRequired(trigger),
                    );
                }
                // A busy holder has not read the receipt. In particular, a pass that
                // outlasts the old five-read/800 ms window cannot turn a committed
                // winner into Unknown (and a silent admission refusal). Wait for the
                // holder within the same bounded recovery window as fresh entry.
                Err(error) if error.is_holder_unavailable() => {
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return ReconciliationDisposition::Unknown;
                    }
                }
                Err(_) => {
                    storage_failures += 1;
                    if storage_failures >= RECONCILE_ATTEMPTS {
                        return ReconciliationDisposition::Unknown;
                    }
                    if connection::join_leaf_wait(
                        std::time::Duration::ZERO,
                        tokio::time::sleep(RECONCILE_BACKOFF),
                    )
                    .await
                    .is_none()
                        || crate::durability::holder_deadline()
                            .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
                    {
                        return ReconciliationDisposition::Unknown;
                    }
                }
            }
        }
    }
}

use super::*;

#[cfg(test)]
#[derive(Default)]
pub(in crate::gameplay_transport) struct HolderCheckoutProbe {
    before_read: tokio::sync::Notify,
    proceed: tokio::sync::Notify,
    read_failed: tokio::sync::Notify,
}

#[cfg(test)]
impl HolderCheckoutProbe {
    pub(in crate::gameplay_transport) async fn pause(&self) {
        self.before_read.notify_one();
        self.proceed.notified().await;
    }

    pub(in crate::gameplay_transport) fn blocked(&self) {
        self.read_failed.notify_one();
    }

    pub(in crate::gameplay_transport) async fn contend(
        &self,
        root: &DurabilityRoot,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.before_read.notified().await;
        // Another foreground pass briefly wins the real holder at the selected checkout.
        let holder = super::super::fixture_checkout(root.checkout_semantic_pass())?;
        self.proceed.notify_one();
        self.read_failed.notified().await;
        holder.run(|_, _| Box::pin(async { Ok(()) })).await
    }

    /// Take the holder at the selected checkout. The caller decides when it comes back.
    pub(in crate::gameplay_transport) async fn take_holder(
        &self,
        root: &DurabilityRoot,
    ) -> Result<crate::durability::IssuedSemanticPass, crate::durability::DurabilityError> {
        self.before_read.notified().await;
        let holder = super::super::fixture_checkout(root.checkout_semantic_pass())?;
        self.proceed.notify_one();
        Ok(holder)
    }

    pub(in crate::gameplay_transport) async fn contend_until_waiting(
        &self,
        root: &DurabilityRoot,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.before_read.notified().await;
        let holder = super::super::fixture_checkout(root.checkout_semantic_pass())?;
        self.proceed.notify_one();
        let read_failed = self.read_failed.notified();
        tokio::select! {
            () = read_failed => {}
            () = async {
                while !root.has_holder_waiter() {
                    tokio::task::yield_now().await;
                }
            } => {}
        }
        holder.run(|_, _| Box::pin(async { Ok(()) })).await
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static MONK_RELEASE_PROBE: std::cell::Cell<Option<std::sync::Arc<HolderCheckoutProbe>>>;
    pub(in crate::gameplay_transport) static CONDITION_RELEASE_PROBE: std::cell::Cell<Option<std::sync::Arc<HolderCheckoutProbe>>>;
}

/// A cancelled release gives up its kill mark's slot while preserving the
/// mark and parked entries for the next owner to reconcile.
struct ReleaseKillAcknowledgement {
    queue: kill_reward::KillSettlementQueue,
    mark: Option<KillReleaseMark>,
}

impl ReleaseKillAcknowledgement {
    async fn settle(&mut self, owner: &ComposedFreshAdmission<'_, '_, '_>, end: ReleaseEnd) {
        owner.settle_kill_release(self.mark, end).await;
        self.mark = None;
    }
}

impl Drop for ReleaseKillAcknowledgement {
    fn drop(&mut self) {
        if let Some(mark) = self.mark {
            mark.settle(&self.queue, ReleaseEnd::Unknown);
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn release_terminal(
        &self,
        admitted: AdmittedSession,
        release: TerminalRelease,
    ) -> GraceExpiryResult {
        if admitted.runtime_actor.is_some_and(|actor| {
            matches!(actor.runtime_scope(), RuntimeScopeRefV1::Instance { .. })
        }) {
            return self.release_activity_terminal(admitted, release).await;
        }
        self.release_terminal_in_scope(admitted, release).await
    }

    pub(in crate::gameplay_transport) async fn release_terminal_in_scope(
        &self,
        admitted: AdmittedSession,
        release: TerminalRelease,
    ) -> GraceExpiryResult {
        self.release_terminal_with_store(
            admitted,
            release,
            FreshAdmissionStore::from_root(self.root.clone()),
            true,
        )
        .await
    }

    pub(in crate::gameplay_transport) async fn release_terminal_with_store(
        &self,
        admitted: AdmittedSession,
        release: TerminalRelease,
        store: FreshAdmissionStore,
        wait_for_combat: bool,
    ) -> GraceExpiryResult {
        let Some(actor) = admitted.runtime_actor else {
            return GraceExpiryResult::NotApplicable;
        };
        let Some(account) = self.activity_runtimes.account_for(admitted) else {
            return GraceExpiryResult::NotApplicable;
        };
        if admitted.controller.is_none()
            && !matches!(
                release,
                TerminalRelease::CapabilityMismatch(_) | TerminalRelease::StaffKickLost(_)
            )
        {
            return GraceExpiryResult::NotApplicable;
        }
        let session = admitted.game_session_id;
        // ATTACK0-RL-03: a closed client stays in the world until its in-fight deadline ends.
        if !matches!(
            release,
            TerminalRelease::UnacceptedJoin(_)
                | TerminalRelease::StaffKick(_)
                | TerminalRelease::StaffKickLost(_)
        ) {
            if wait_for_combat {
                while self.hold_while_in_fight(actor, session).await {}
            } else if self.terminal_combat_pending(actor, session).await {
                return GraceExpiryResult::Unknown;
            }
        }
        // Keep preference through the existing release attempts, after any
        // combat hold has ended; a single busy read must not drop the demand.
        let Ok(_foreground) = self.root.foreground_demand() else {
            return GraceExpiryResult::Unknown;
        };
        let token = {
            if !self.settle_paid_quest_callbacks(session).await
                || !self.end_door_calls(session).await
            {
                return GraceExpiryResult::Unknown;
            }
            let mut runtime = self.runtime.lock().await;
            if self.has_pending_paid_quest_callback(session) {
                return GraceExpiryResult::Unknown;
            }
            let Ok(token) = release.fence(&mut runtime) else {
                return GraceExpiryResult::Unknown;
            };
            token
        };
        let mut hold = FenceHold::new(session, token);
        let mut settled_death = None;
        let mut kills = None;
        let abandoned = matches!(release, TerminalRelease::Abandoned(_));
        let mut backoff = RECONCILE_BACKOFF;
        let mut next_backoff = || {
            let pause = backoff;
            backoff = backoff.saturating_mul(2).min(EXPIRY_MAX_BACKOFF);
            pause
        };
        let mut attempt = 0;
        while retries_release(attempt, abandoned) {
            attempt = attempt.saturating_add(1);
            let step = Box::pin(self.release_attempt(
                &admitted,
                &store,
                release,
                &mut hold,
                &mut settled_death,
                &mut kills,
            ))
            .await;
            match step {
                ReleaseAttempt::Done(result) => return result,
                ReleaseAttempt::Retry(_) | ReleaseAttempt::Unknown => {
                    tokio::time::sleep(next_backoff()).await;
                }
            }
        }
        if matches!(
            release,
            TerminalRelease::CapabilityMismatch(_) | TerminalRelease::StaffKickLost(_)
        ) {
            // D449: an unproven mismatch release is reconciled from the durable row. TERMINAL
            // settles as released; a session still holding the lease gives back this release's
            // hold, and the epoch fence is lifted once no other release holds it, so the client's
            // retry can repeat the release.
            // Every attempt gave up its kill hold, so the kill mark is reconciled, not settled.
            return match self.settle_unended(&store, actor, &mut hold).await {
                UnendedSettle::Terminal => {
                    self.reconcile_kill_release(kills, ReleaseEnd::Committed)
                        .await;
                    let result = self.retire_reconciled(account, session, actor).await;
                    self.forget_kill_release(kills).await;
                    result
                }
                UnendedSettle::Lifted => {
                    self.reconcile_kill_release(kills, ReleaseEnd::Retryable)
                        .await;
                    GraceExpiryResult::Unknown
                }
                // The fence stays: the epoch's grace expiry, which joins the same token, takes
                // the hold over instead of counting it again.
                UnendedSettle::Unknown => {
                    self.states.fence_holders.keep(hold);
                    GraceExpiryResult::Unknown
                }
            };
        }
        GraceExpiryResult::Unknown
    }

    /// One attempt of a terminal release (`release_terminal`, `release_logout`): the death
    /// settle, the fence, the actor-end saves, the §1.3 kill seal, the durable transaction and
    /// its settle. `kills` keeps the attempt's kill mark for a later reconcile.
    pub(in crate::gameplay_transport) async fn release_attempt(
        &self,
        admitted: &AdmittedSession,
        store: &FreshAdmissionStore,
        release: TerminalRelease,
        hold: &mut FenceHold,
        settled_death: &mut Option<actor_spell::PlayerDeath>,
        kills: &mut Option<KillReleaseMark>,
    ) -> ReleaseAttempt {
        let Some(actor) = admitted.runtime_actor else {
            return ReleaseAttempt::Done(GraceExpiryResult::NotApplicable);
        };
        let Some(account) = self.activity_runtimes.account_for(*admitted) else {
            return ReleaseAttempt::Done(GraceExpiryResult::NotApplicable);
        };
        if admitted.controller.is_none()
            && !matches!(
                release,
                TerminalRelease::CapabilityMismatch(_) | TerminalRelease::StaffKickLost(_)
            )
        {
            return ReleaseAttempt::Done(GraceExpiryResult::NotApplicable);
        }
        use super::super::logout::enter_logout_stage;
        let session = admitted.game_session_id;
        enter_logout_stage("release_drome_sync");
        if !self.drome_sync(session, true).await {
            return ReleaseAttempt::Retry("release_drome_sync");
        }
        let account_id = canonical_uuid(&account);
        enter_logout_stage("release_death_save");
        if !self
            .settle_released_death(actor, session, settled_death)
            .await
        {
            return ReleaseAttempt::Retry("release_death_save");
        }
        // Settle committed item successors while this owner still holds its live lease.
        enter_logout_stage("release_item_effects");
        if !self.reconcile_pending_item_effects(actor, session).await
            || !self.settle_pending_world_use_before_release(admitted).await
            || !super::super::item_use::gourmet::resolve(self, actor, session).await
            || !super::super::hireling::resolve_pending_lamp(self, actor, session).await
        {
            return ReleaseAttempt::Retry("release_item_effects");
        }
        enter_logout_stage("release_list_save");
        let Some(leaving) = self
            .leave_list(admitted.item_fence, super::super::list_end::LEFT_WITHIN)
            .await
        else {
            return ReleaseAttempt::Retry("release_list_save");
        };
        enter_logout_stage("release_timed_equipment");
        if !self.stop_timed_actor(actor, session).await {
            return ReleaseAttempt::Retry("release_timed_equipment");
        }

        enter_logout_stage("release_fence_wait");
        match self
            .fence_transition(actor, hold, matches!(release, TerminalRelease::Logout(_)))
            .await
        {
            FenceStep::Fenced => {}
            FenceStep::Wait => return ReleaseAttempt::Retry("release_fence_wait"),
            FenceStep::Refused(_) => return ReleaseAttempt::Done(GraceExpiryResult::Unknown),
        }
        // A logout's fence is its own minted transition id: one per attempt.
        let logout = match (release, hold.token) {
            (TerminalRelease::Logout(transport), TransitionFence::Transition(attempt)) => {
                Some((transport, attempt))
            }
            (TerminalRelease::Logout(_), TransitionFence::GraceExpiry(_)) => {
                return ReleaseAttempt::Done(GraceExpiryResult::Unknown);
            }
            (
                TerminalRelease::Abandoned(_)
                | TerminalRelease::UnacceptedJoin(_)
                | TerminalRelease::CapabilityMismatch(_)
                | TerminalRelease::StaffKick(_)
                | TerminalRelease::StaffKickLost(_),
                _,
            ) => None,
        };
        // SPELL-D8 §8.2 save point 1: the actor's monk values are durable, or fenced out,
        // before the release can end the Character lease.
        enter_logout_stage("release_mute_or_wheel_save");
        if !self.persist_chat_mute(session).await
            || !self.save_wheel_gift(actor, session, true).await
        {
            return ReleaseAttempt::Retry("release_wheel_or_monk_save");
        }
        #[cfg(test)]
        let monk_probe = MONK_RELEASE_PROBE
            .try_with(std::cell::Cell::take)
            .ok()
            .flatten();
        #[cfg(test)]
        if let Some(probe) = &monk_probe {
            probe.pause().await;
        }
        enter_logout_stage("release_monk_save");
        if self.save_monk_state(admitted, actor).await == monk_save::MonkSave::Unknown {
            #[cfg(test)]
            if let Some(probe) = monk_probe {
                probe.blocked();
            }
            return ReleaseAttempt::Retry("release_wheel_or_monk_save");
        }
        enter_logout_stage("release_spell_training");
        if self.save_spell_training(actor, session, true).await
            == actor_spell::TrainingSave::Unknown
        {
            return ReleaseAttempt::Retry("release_spell_training");
        }
        enter_logout_stage("release_gourmet_checkpoint");
        if !super::super::item_use::gourmet::checkpoint_at_actor_end(self, actor, session).await {
            return ReleaseAttempt::Retry("release_gourmet_checkpoint");
        }
        #[cfg(test)]
        let probe = CONDITION_RELEASE_PROBE
            .try_with(std::cell::Cell::take)
            .ok()
            .flatten();
        #[cfg(test)]
        if let Some(probe) = &probe {
            probe.pause().await;
        }
        enter_logout_stage("release_condition_save");
        if !self.save_conditions_at_actor_end(actor, session).await {
            #[cfg(test)]
            if let Some(probe) = probe {
                probe.blocked();
            }
            return ReleaseAttempt::Retry("release_condition_save");
        }
        // A commit that settles on its own hides the actor's current food and vitals from the
        // position below. Nothing irrevocable has happened yet, so the end tries again first.
        enter_logout_stage("release_position_pending");
        if !hold.finish_logout
            && self.final_position_settles(session, actor).await
            && hold.position_wait.take()
        {
            #[cfg(test)]
            super::super::logout::pause_durability_retry("release_position_pending").await;
            return ReleaseAttempt::Retry("release_position_pending");
        }
        // KILL-REWARD-COMP-1 §1.3: the session's own kills settle before it ends.
        enter_logout_stage("release_kill_rewards");
        let queue = self.states.attack.lock().await.kills().clone();
        #[cfg(test)]
        super::super::logout::pause_durability_retry("release_kill_reward_fence").await;
        *kills = match self.seal_kill_rewards(session).await {
            KillRelease::Send(mark) => mark,
            KillRelease::Deferred => return ReleaseAttempt::Retry("release_kill_rewards"),
        };
        let kills = *kills;
        let mut kill_acknowledgement = ReleaseKillAcknowledgement { queue, mark: kills };
        // A boss that died since the callbacks settled charges its cooldown, too.
        if !self.settle_kill_charges(session).await {
            kill_acknowledgement
                .settle(self, ReleaseEnd::Retryable)
                .await;
            return ReleaseAttempt::Retry("release_boss_cooldowns");
        }
        // The same for what a quest script owes since then.
        if !Box::pin(self.settle_script_debts(session, true)).await {
            kill_acknowledgement
                .settle(self, ReleaseEnd::Retryable)
                .await;
            return ReleaseAttempt::Retry("release_quest_script_debts");
        }
        // Once a clean end is committed or its write is in doubt, this
        // token belongs to terminal completion. Its actor must not resume.
        use actor_spell::FamiliarLogoutSave::{CheckoutBusy, Saved, Unknown};
        #[cfg(test)]
        super::super::logout::pause_durability_retry("release_familiar_fence").await;
        enter_logout_stage("release_familiar_save");
        let familiar = self
            .save_familiar_at_actor_end(actor, session, logout)
            .await;
        if let Some((transport, attempt)) = logout {
            hold.finish_logout |= familiar == Saved
                || (familiar == Unknown
                    && self
                        .states
                        .spell_states
                        .lock()
                        .await
                        .pending_familiar_logouts
                        .iter()
                        .any(|pending| {
                            pending.belongs_to(
                                actor,
                                session,
                                actor_spell::FamiliarActorEnd::Logout(transport, attempt),
                            )
                        }));
        }
        if hold.finish_logout {
            self.states.fence_holders.keep(hold.clone());
        }
        if matches!(familiar, CheckoutBusy | Unknown) {
            kill_acknowledgement
                .settle(self, ReleaseEnd::Retryable)
                .await;
            return if hold.finish_logout {
                ReleaseAttempt::Unknown
            } else {
                ReleaseAttempt::Retry("release_familiar_save")
            };
        }
        // CHAR-POSITION-0 §3.2 "At logout": the release writes the fenced actor's cell.
        enter_logout_stage("release_final_position");
        let (releasing, missing_position) = self.final_position_store(store, session, actor).await;
        enter_logout_stage("release_offline_training");
        let Some(releasing) = self
            .training_release_store(releasing, admitted, logout.is_some())
            .await
        else {
            kill_acknowledgement
                .settle(self, ReleaseEnd::Retryable)
                .await;
            return if hold.finish_logout {
                ReleaseAttempt::Unknown
            } else {
                ReleaseAttempt::Retry("release_offline_training")
            };
        };
        let releasing = self.journal_logout_store(releasing, admitted.world_id);
        enter_logout_stage("release_commit");
        let outcome = AdmissionRetryBudget::for_root(&session, self.root)
            .retry_durability("release_commit", async || match release {
                TerminalRelease::Abandoned(transport) => {
                    releasing
                        .release_abandoned_session(session, &account_id, transport)
                        .await
                }
                TerminalRelease::CapabilityMismatch(epoch) => {
                    releasing
                        .release_capability_mismatch(session, &account_id, epoch)
                        .await
                }
                TerminalRelease::StaffKickLost(epoch) => {
                    releasing
                        .release_staff_lost_session(session, &account_id, epoch)
                        .await
                }
                TerminalRelease::Logout(transport)
                | TerminalRelease::StaffKick(transport)
                | TerminalRelease::UnacceptedJoin(transport) => {
                    releasing
                        .release_logout_session(session, &account_id, transport)
                        .await
                }
            })
            .await;
        if ends_session(&outcome) {
            #[cfg(feature = "qualification-clock")]
            if matches!(release, TerminalRelease::Logout(_)) {
                super::super::connection::step_clock_trace::record_logout_release();
            }
            // PREM-1b (D476): the session is over, whether abandoned, mismatched or logged out;
            // its Premium pulls stop, as at grace expiry.
            self.release_premium(account, session);
        }
        enter_logout_stage("release_retire");
        match outcome {
            Ok(ExpiredLossReleaseV1::NotApplicable | ExpiredLossReleaseV1::NotExpired { .. }) => {
                if hold.finish_logout {
                    kill_acknowledgement.settle(self, ReleaseEnd::Unknown).await;
                    return ReleaseAttempt::Unknown;
                }
                match self.settle_unended(store, actor, hold).await {
                    UnendedSettle::Lifted => {
                        kill_acknowledgement
                            .settle(self, ReleaseEnd::Retryable)
                            .await;
                        ReleaseAttempt::Done(GraceExpiryResult::NotApplicable)
                    }
                    UnendedSettle::Terminal => {
                        kill_acknowledgement
                            .settle(self, ReleaseEnd::Committed)
                            .await;
                        let result = self.retire_reconciled(account, session, actor).await;
                        self.forget_kill_release(kills).await;
                        ReleaseAttempt::Done(result)
                    }
                    UnendedSettle::Unknown => {
                        kill_acknowledgement.settle(self, ReleaseEnd::Unknown).await;
                        ReleaseAttempt::Unknown
                    }
                }
            }
            Ok(ExpiredLossReleaseV1::Released { .. } | ExpiredLossReleaseV1::Terminal) => {
                leaving.released();
                Self::report_missing_final_position(missing_position);
                kill_acknowledgement
                    .settle(self, ReleaseEnd::Committed)
                    .await;
                let result = self
                    .retire_with_offline_ack(session, actor, logout.is_some())
                    .await;
                self.forget_kill_release(kills).await;
                ReleaseAttempt::Done(result)
            }
            // The release never obtained a holder. Keep the same transition
            // owner and retry from the existing fenced release path.
            Err(error) if error.is_holder_unavailable() => {
                kill_acknowledgement
                    .settle(self, ReleaseEnd::Retryable)
                    .await;
                if hold.finish_logout {
                    ReleaseAttempt::Unknown
                } else {
                    ReleaseAttempt::Retry("release_commit_holder")
                }
            }
            // Unknown outcome: keep the fence and the kill mark; the retry reconciles from
            // the durable row.
            Err(_) => {
                kill_acknowledgement.settle(self, ReleaseEnd::Unknown).await;
                ReleaseAttempt::Unknown
            }
        }
    }

    /// D449 (ARCH-BATCH-ITEM-EQUIP-PACKETS §1.13): a resume that passed every check but the
    /// capability check ends the lost session in a terminal release with no successor, so the
    /// client's fresh admission finds the character free. Nothing is resumed; the lost entry
    /// is dropped once the release is durable.
    pub(crate) async fn release_capability_mismatch(
        &self,
        lost: AdmittedSession,
        epoch: ControlLossEpochRefV1,
    ) -> GraceExpiryResult {
        let result = self
            .release_terminal(lost, TerminalRelease::CapabilityMismatch(epoch))
            .await;
        if result == GraceExpiryResult::Released {
            self.forget_lost(lost.game_session_id, lost.continuity.connection_generation);
        }
        result
    }

    /// Staff rejection is a terminal owner, not reconnect grace. The caller must
    /// independently prove the captured kick or active enforcement restriction immediately
    /// before invoking this method; the release re-proves the exact controller.
    pub(in crate::gameplay_transport) async fn release_staff_session(
        &self,
        admitted: AdmittedSession,
    ) -> GraceExpiryResult {
        let Some(controller) = admitted.controller else {
            return GraceExpiryResult::NotApplicable;
        };
        let store = FreshAdmissionStore::from_root(self.root.clone());
        // Grace expiry polls this before every release attempt: a busy holder is waited
        // for in turn, or the poll loses it to steady holder use and the release never runs.
        let Ok(retry) =
            AdmissionRetryBudget::for_foreground_root(&admitted.game_session_id, self.root)
        else {
            return GraceExpiryResult::Unknown;
        };
        let current = match retry
            .retry_durability("staff_release", || {
                store.try_current_session(admitted.game_session_id)
            })
            .await
        {
            Ok(current) => current,
            Err(_) => return GraceExpiryResult::Unknown,
        };
        let Some(fence) = super::item_fence_of(current) else {
            return GraceExpiryResult::NotApplicable;
        };
        if fence.connection_generation.get() != admitted.continuity.connection_generation {
            return GraceExpiryResult::NotApplicable;
        }
        let release = match current.session_state() {
            GameSessionState::Active
                if current.current_transport() == Some(controller.transport) =>
            {
                TerminalRelease::StaffKick(controller.transport)
            }
            GameSessionState::Reconnectable if current.current_transport().is_none() => {
                let Some(epoch) = current.current_control_loss_epoch() else {
                    return GraceExpiryResult::NotApplicable;
                };
                let Ok(account) = crate::domain::AccountId::from_bytes(controller.account_id)
                else {
                    return GraceExpiryResult::NotApplicable;
                };
                match retry
                    .retry_durability("staff_release", || {
                        self.root.staff_lost_session_kicked(
                            self.character,
                            self.holder,
                            fence,
                            account,
                            epoch,
                        )
                    })
                    .await
                {
                    Ok(true) => TerminalRelease::StaffKickLost(epoch),
                    Ok(false) => return GraceExpiryResult::NotApplicable,
                    Err(_) => return GraceExpiryResult::Unknown,
                }
            }
            _ => return GraceExpiryResult::NotApplicable,
        };
        match retry
            .retry_durability("staff_release", || {
                self.root
                    .staff_live_status(self.character, self.holder, fence)
            })
            .await
        {
            Ok(status) if status.banned || status.kicked => {}
            Ok(_) => return GraceExpiryResult::NotApplicable,
            Err(_) => return GraceExpiryResult::Unknown,
        }
        self.release_terminal(admitted, release).await
    }

    pub(in crate::gameplay_transport) async fn release_abandoned_session(
        &self,
        admitted: AdmittedSession,
    ) -> GraceExpiryResult {
        let Some(controller) = admitted.controller else {
            return GraceExpiryResult::NotApplicable;
        };
        self.release_terminal(admitted, TerminalRelease::Abandoned(controller.transport))
            .await
    }
}

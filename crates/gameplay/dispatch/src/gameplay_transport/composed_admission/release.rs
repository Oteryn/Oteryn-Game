use super::super::logout::{ReleaseProgress, ReleaseRetryStage, log_release_retry};
use super::*;

#[cfg(test)]
#[derive(Default)]
pub(in crate::gameplay_transport) struct HolderCheckoutProbe {
    before_read: tokio::sync::Notify,
    proceed: tokio::sync::Notify,
    read_failed: tokio::sync::Notify,
}

#[cfg(test)]
#[derive(Debug)]
pub(in crate::gameplay_transport) enum HolderCheckoutProbeError {
    Checkout(crate::durability::DurabilityError),
    Return(crate::durability::DurabilityError),
}

#[cfg(test)]
impl std::fmt::Display for HolderCheckoutProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (stage, error) = match self {
            Self::Checkout(error) => ("competing semantic holder checkout", error),
            Self::Return(error) => ("competing semantic holder return", error),
        };
        write!(f, "{stage}: {error:?}")
    }
}

#[cfg(test)]
impl std::error::Error for HolderCheckoutProbeError {}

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
    ) -> Result<(), HolderCheckoutProbeError> {
        self.contend_with(root, async {}).await
    }

    pub(in crate::gameplay_transport) async fn contend_with<T>(
        &self,
        root: &DurabilityRoot,
        after_refusal: impl Future<Output = T>,
    ) -> Result<T, HolderCheckoutProbeError> {
        self.before_read.notified().await;
        // Another foreground pass briefly wins the real holder at the selected checkout.
        let holder = AdmissionRetryBudget::for_release_holder(root)
            .retry_durability("release_probe_checkout", || async {
                root.try_issue_semantic_pass()
            })
            .await
            .map_err(HolderCheckoutProbeError::Checkout)?;
        self.proceed.notify_one();
        self.read_failed.notified().await;
        let result = after_refusal.await;
        holder
            .run(|_, _| Box::pin(async { Ok(()) }))
            .await
            .map_err(HolderCheckoutProbeError::Return)?;
        Ok(result)
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static CONDITION_RELEASE_PROBE: std::cell::Cell<Option<std::sync::Arc<HolderCheckoutProbe>>>;
    pub(in crate::gameplay_transport) static FAMILIAR_READ_CHECKOUT_PROBE: std::cell::Cell<Option<std::sync::Arc<HolderCheckoutProbe>>>;
    pub(in crate::gameplay_transport) static FAMILIAR_WRITE_CHECKOUT_PROBE: std::cell::Cell<Option<std::sync::Arc<HolderCheckoutProbe>>>;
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
            TerminalRelease::StaffKick(_) | TerminalRelease::StaffKickLost(_)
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
            if !self.settle_paid_quest_callbacks(session).await {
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
        let mut progress = ReleaseProgress::default();
        let started = tokio::time::Instant::now();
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
            match self
                .release_attempt(&admitted, &store, release, &mut hold, &mut progress)
                .await
            {
                Ok(ReleaseAttempt::Done(result)) => {
                    if result == GraceExpiryResult::Unknown {
                        self.states.fence_holders.keep(hold);
                    }
                    return result;
                }
                Err(stage) => log_release_retry(self.root, stage, None, attempt, started),
                Ok(ReleaseAttempt::Unknown) => {}
            }
            tokio::time::sleep(next_backoff()).await;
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
                    self.reconcile_kill_release(progress.kills, ReleaseEnd::Committed)
                        .await;
                    let result = self.retire_reconciled(account, session, actor).await;
                    self.forget_kill_release(progress.kills).await;
                    result
                }
                UnendedSettle::Lifted => {
                    self.reconcile_kill_release(progress.kills, ReleaseEnd::Retryable)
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
        self.states.fence_holders.keep(hold);
        GraceExpiryResult::Unknown
    }

    /// One attempt of a terminal release (`release_terminal`, `release_logout`): the death
    /// settle, the fence, the actor-end saves, the §1.3 kill seal, the durable transaction and
    /// its settle. Progress keeps the attempt's kill mark for a later reconcile.
    pub(in crate::gameplay_transport) async fn release_attempt(
        &self,
        admitted: &AdmittedSession,
        store: &FreshAdmissionStore,
        release: TerminalRelease,
        hold: &mut FenceHold,
        progress: &mut ReleaseProgress<'_>,
    ) -> Result<ReleaseAttempt, ReleaseRetryStage> {
        let Some(actor) = admitted.runtime_actor else {
            return Ok(ReleaseAttempt::Done(GraceExpiryResult::NotApplicable));
        };
        let Some(account) = self.activity_runtimes.account_for(*admitted) else {
            return Ok(ReleaseAttempt::Done(GraceExpiryResult::NotApplicable));
        };
        if admitted.controller.is_none()
            && !matches!(
                release,
                TerminalRelease::CapabilityMismatch(_) | TerminalRelease::StaffKickLost(_)
            )
        {
            return Ok(ReleaseAttempt::Done(GraceExpiryResult::NotApplicable));
        }
        let session = admitted.game_session_id;
        if !self.drome_sync(session, true).await {
            return Err(ReleaseRetryStage::Drome);
        }
        let account_id = canonical_uuid(&account);
        if !self
            .settle_released_death(actor, session, &mut progress.settled_death)
            .await
        {
            return Err(ReleaseRetryStage::Death);
        }
        if !self.stop_timed_actor(actor, session).await {
            return Err(ReleaseRetryStage::TimedItems);
        }
        // Settle committed item successors while this owner still holds its live lease.
        if !self.reconcile_pending_item_effects(actor, session).await {
            return Err(ReleaseRetryStage::ItemEffects);
        }
        match self
            .fence_transition(actor, hold, matches!(release, TerminalRelease::Logout(_)))
            .await
        {
            FenceStep::Fenced => {}
            FenceStep::Wait => return Err(ReleaseRetryStage::Fence),
            FenceStep::Refused(_) => return Ok(ReleaseAttempt::Done(GraceExpiryResult::Unknown)),
        }
        // A logout's fence is its own minted transition id: one per release command.
        let logout = match (release, hold.token) {
            (TerminalRelease::Logout(transport), TransitionFence::Transition(attempt)) => {
                Some((transport, attempt))
            }
            (TerminalRelease::Logout(_), TransitionFence::GraceExpiry(_)) => {
                return Ok(ReleaseAttempt::Done(GraceExpiryResult::Unknown));
            }
            (
                TerminalRelease::Abandoned(_)
                | TerminalRelease::CapabilityMismatch(_)
                | TerminalRelease::StaffKick(_)
                | TerminalRelease::StaffKickLost(_),
                _,
            ) => None,
        };
        // SPELL-D8 §8.2 save point 1: the actor's monk values are durable, or fenced out,
        // before the release can end the Character lease.
        #[cfg(test)]
        super::super::logout::pause_logout_checkout("wheel_monk").await;
        if !self.save_wheel_gift(actor, session, true).await {
            return Err(ReleaseRetryStage::WheelGift);
        }
        if self.save_monk_state(admitted, actor).await == monk_save::MonkSave::Unknown {
            return Err(ReleaseRetryStage::Monk);
        }
        if self.save_spell_training(actor, session, true).await
            == actor_spell::TrainingSave::Unknown
        {
            return Err(ReleaseRetryStage::SpellTraining);
        }
        if !super::super::item_use::gourmet::checkpoint_at_actor_end(self, actor, session).await {
            return Err(ReleaseRetryStage::Gourmet);
        }
        #[cfg(test)]
        if let Ok(Some(probe)) = super::super::logout::LOGOUT_RELEASE_PROBE
            .try_with(|probe| probe.first_retry.get().is_none().then(|| probe.clone()))
        {
            probe.before_conditions.notify_one();
            probe.resume_conditions.notified().await;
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
        #[cfg(test)]
        super::super::logout::pause_logout_checkout("conditions").await;
        // Retry this checkpoint under the existing logout fence. The holder can now
        // serve the deferred read/write directly, without re-running earlier saves.
        loop {
            let stage = match self.save_conditions_at_actor_end(actor, session).await {
                Ok(true) => break,
                Err(crate::durability::DurabilityError::RootUnavailable) => {
                    ReleaseRetryStage::ConditionsHolder
                }
                _ => ReleaseRetryStage::Conditions,
            };
            #[cfg(test)]
            if let Some(probe) = &probe {
                probe.blocked();
            }
            if !progress.retry_conditions(stage).await {
                return Err(stage);
            }
        }
        // KILL-REWARD-COMP-1 §1.3: the session's own kills settle before it ends.
        #[cfg(test)]
        super::super::logout::pause_logout_checkout("kill_rewards").await;
        progress.kills = match self.seal_kill_rewards(session).await {
            KillRelease::Send(mark) => mark,
            KillRelease::Deferred => return Err(ReleaseRetryStage::KillRewards),
        };
        let kills = progress.kills;
        // The familiar's actor-end snapshot is the last save before the durable release, so no
        // retryable step can follow a committed logout snapshot and leave the session running
        // on it (#2127 Codex P1 4279636456).
        #[cfg(test)]
        super::super::logout::pause_logout_checkout("familiar").await;
        if self
            .save_familiar_at_actor_end(actor, session, logout, progress.checkout_budget())
            .await
            == actor_spell::FamiliarLogoutSave::Unknown
        {
            self.settle_kill_release(kills, ReleaseEnd::Retryable).await;
            return Err(ReleaseRetryStage::Familiar);
        }
        // CHAR-POSITION-0 §3.2 "At logout": the release writes the fenced actor's cell.
        let releasing = self.final_position_store(store, session, actor).await;
        let Some(releasing) = self
            .training_release_store(releasing, admitted, logout.is_some())
            .await
        else {
            self.settle_kill_release(kills, ReleaseEnd::Retryable).await;
            return Err(ReleaseRetryStage::OfflineTraining);
        };
        let releasing = self.journal_logout_store(releasing, admitted.world_id);
        // The terminal release and logout callers already retain foreground demand.
        // Use the lifecycle recovery window for the final write's holder checkout.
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
                TerminalRelease::Logout(transport) | TerminalRelease::StaffKick(transport) => {
                    releasing
                        .release_logout_session(session, &account_id, transport)
                        .await
                }
            })
            .await;
        if ends_session(&outcome) {
            // PREM-1b (D476): the session is over, whether abandoned, mismatched or logged out;
            // its Premium pulls stop, as at grace expiry.
            self.release_premium(account, session);
        }
        Ok(match outcome {
            Ok(ExpiredLossReleaseV1::NotApplicable | ExpiredLossReleaseV1::NotExpired { .. }) => {
                match self.settle_unended(store, actor, hold).await {
                    UnendedSettle::Lifted => {
                        self.settle_kill_release(kills, ReleaseEnd::Retryable).await;
                        ReleaseAttempt::Done(GraceExpiryResult::NotApplicable)
                    }
                    UnendedSettle::Terminal => {
                        self.settle_kill_release(kills, ReleaseEnd::Committed).await;
                        let result = self.retire_reconciled(account, session, actor).await;
                        self.forget_kill_release(kills).await;
                        ReleaseAttempt::Done(result)
                    }
                    UnendedSettle::Unknown => {
                        self.settle_kill_release(kills, ReleaseEnd::Unknown).await;
                        ReleaseAttempt::Unknown
                    }
                }
            }
            Ok(ExpiredLossReleaseV1::Released { .. } | ExpiredLossReleaseV1::Terminal) => {
                self.settle_kill_release(kills, ReleaseEnd::Committed).await;
                let result = self.retire(session, actor).await;
                self.forget_kill_release(kills).await;
                ReleaseAttempt::Done(result)
            }
            // Unknown outcome: keep the fence and the kill mark; the retry reconciles from
            // the durable row.
            Err(_) => {
                self.settle_kill_release(kills, ReleaseEnd::Unknown).await;
                ReleaseAttempt::Unknown
            }
        })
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
    /// independently prove the captured kick or active account ban immediately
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
                store.current_session(admitted.game_session_id)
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

use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Drop the lost entry of `session` only if it is still the one that ended at
    /// `generation`; a later resumed and lost again connection keeps its own entry.
    /// Keep this conditional removal separate from terminal cleanup: resume uses it too.
    pub(in crate::gameplay_transport) fn forget_lost(
        &self,
        session: GameSessionId,
        generation: u64,
    ) {
        self.states.remove_lost_if(session, |entry| {
            entry.continuity.connection_generation == generation
        });
    }

    /// CHARM-DESC-FENCE-LEASE step (a): fence the slot's damage writes for `session` under the
    /// runtime lock, with no I/O while it is held. Another unsettled transition of the session
    /// is waited for, never replaced.
    pub(in crate::gameplay_transport) async fn fence_transition(
        &self,
        actor: ExactActorRef,
        hold: &mut FenceHold,
        logout: bool,
    ) -> FenceStep {
        if self.states.player_trades.transitioning(hold.session)
            && self.optional_spell_lane_permit().await.is_none()
        {
            return FenceStep::Wait;
        }
        let mut runtime = self.runtime.lock().await;
        // IDLEKICK: the tile can change after the idle/fight observation or while actor-end
        // settlement waits on I/O. Recheck atomically with installing the real write fence,
        // rather than merely minting its token. Unknown tiles also authorize no logout.
        if logout && self.no_logout_tile(&mut runtime, actor) != Some(false) {
            return FenceStep::Wait;
        }
        if self.states.player_trades.transitioning(hold.session) {
            return FenceStep::Wait;
        }
        self.states.player_trades.cancel(hold.session);
        match self.states.fence_holders.fence(&mut runtime, actor, hold) {
            Ok(()) => FenceStep::Fenced,
            Err(CarrierError::WriteFenceBusy) => FenceStep::Wait,
            Err(error) => {
                if !hold.finish_logout {
                    self.states.fence_holders.release(hold);
                }
                FenceStep::Refused(error)
            }
        }
    }

    /// Step (c) for a durable outcome that did not end the hold in this attempt (`NotApplicable`,
    /// `NotExpired`): lift the fence with its exact token only if a durable read shows the session
    /// still holding the lease. TERMINAL is absorbing, so a non-terminal read after the attempt
    /// proves the session held it at the attempt too. A terminal row settles as terminal, with the
    /// session kept fenced; an unreadable row keeps the fence. A fence another release of the
    /// epoch still holds is left to it (`FenceHolders`); a resume of the epoch may already have
    /// lifted it.
    pub(in crate::gameplay_transport) async fn settle_unended(
        &self,
        store: &FreshAdmissionStore,
        actor: ExactActorRef,
        hold: &mut FenceHold,
    ) -> UnendedSettle {
        let Ok(current) = AdmissionRetryBudget::for_command(self.root)
            .retry_durability("logout_settle", async || {
                store.try_current_session(hold.session).await
            })
            .await
        else {
            return UnendedSettle::Unknown;
        };
        if current.session_state() == GameSessionState::Terminal {
            #[cfg(feature = "qualification-clock")]
            super::super::connection::step_clock_trace::record_logout_release();
            return UnendedSettle::Terminal;
        }
        match self
            .states
            .fence_holders
            .lift(&mut *self.runtime.lock().await, actor, hold)
        {
            Ok(()) => UnendedSettle::Lifted,
            Err(_) => UnendedSettle::Unknown,
        }
    }

    /// Step (c) for a TERMINAL session: the durable fact that allows removing the exact actor.
    /// Its fence is never lifted; the slot goes with it.
    pub(in crate::gameplay_transport) async fn retire(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> GraceExpiryResult {
        self.retire_with_offline_ack(session, actor, false).await
    }

    pub(super) async fn retire_with_offline_ack(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        committed_logout: bool,
    ) -> GraceExpiryResult {
        // The caller already proved TERMINAL. Complete refusal-cache cleanup
        // before removing the actor, so cancellation still leaves the existing
        // release owner able to retry; never drop an unknown physical token.
        if self
            .prune_refused_activity_attempts(
                crate::gameplay_transport::activity_runtime::ActivityRefusalPrune::Terminal(
                    session,
                ),
            )
            .await
            .is_err()
        {
            return GraceExpiryResult::Unknown;
        }
        let (removed, scope) = {
            let mut runtime = self.runtime.lock().await;
            if self.has_pending_paid_quest_callback(session) {
                return GraceExpiryResult::Unknown;
            }
            if let Ok(house) = runtime.house_actor_state(actor, session) {
                (
                    runtime.remove_terminal_house_session(session, actor),
                    house.scope,
                )
            } else {
                (
                    runtime.remove_terminal_session(session, actor),
                    runtime.binding().runtime_scope(),
                )
            }
        };
        match removed {
            Ok(()) => {
                self.activity_runtimes
                    .forget_terminal_connection(session, actor);
                self.states.training.forget(session).await;
                // Presence is advisory. Look up the canonical character even without
                // a local chat entry, using a single checkout when the holder is busy.
                let store = FreshAdmissionStore::from_root(self.root.clone());
                let current = AdmissionRetryBudget::for_optional_read(self.root)
                    .retry_durability("retire_session", async || {
                        store.try_current_session(session).await
                    })
                    .await;
                if let Ok(current) = current
                    && current.session_state() == GameSessionState::Terminal
                    && let Ok(target) = oteryn_protocol_oteryn::CharacterId::decode(
                        current.current_character_lease().character_id().as_bytes(),
                    )
                {
                    self.vip_presence_publish_target(target, None).await;
                }
                self.states.forget_session(session);
                #[cfg(test)]
                super::super::logout::pause_durability_retry("retired_before_offline_ack").await;
                // The exact retirement establishes which runtime owned the actor.
                // The durable acknowledgement independently checks scope, ownership
                // generation and terminal claims against the session row.
                // A committed Channel logout can leave a busy acknowledgement
                // to the node's offline reconciliation after exact retirement.
                let defer_busy = committed_logout
                    && matches!(scope, crate::foundation::RuntimeScopeRefV1::Channel { .. });
                let budget = if defer_busy {
                    AdmissionRetryBudget::for_optional_read(self.root)
                } else {
                    AdmissionRetryBudget::for_command(self.root)
                };
                let acknowledgment = budget
                    .retry_durability("account_closure", async || {
                        let absent = {
                            let runtime = self.runtime.lock().await;
                            runtime
                                .prove_player_session_absent_in(session, scope)
                                .ok()
                                .flatten()
                        }
                        .ok_or(crate::durability::DurabilityError::CommitRejected)?;
                        self.root
                            .acknowledge_account_closure_offline(
                                self.character,
                                self.holder,
                                absent,
                            )
                            .await
                    })
                    .await;
                if let Err(error) = acknowledgment
                    && !(defer_busy && error.is_holder_unavailable())
                {
                    return GraceExpiryResult::Unknown;
                }
                GraceExpiryResult::Released
            }
            Err(_) => GraceExpiryResult::Unknown,
        }
    }

    /// PREM-1b (D476, #1722 Codex P2 4176492358): a release whose durable attempt did not end
    /// the session, but whose reconciliation found it TERMINAL, retires it and stops its Premium
    /// pulls like a proven release does.
    pub(in crate::gameplay_transport) async fn retire_reconciled(
        &self,
        account_id: [u8; 16],
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> GraceExpiryResult {
        self.release_premium(account_id, session);
        self.retire(session, actor).await
    }

    /// The fence, monk save, durable commit and settle steps of a terminal release that a
    /// connection decides (abandoned resume, capability mismatch), under one transition token
    /// minted for it. The actor leaves the Channel only after the durable TERMINAL fact.
    /// ATTACK0-RL-03 (ATTACK-0 §4): while `actor` has a running in-fight deadline, wait one hold
    /// step, run the Channel's coalesced monster melee pass and return `true`, so the caller
    /// checks again (a hit taken meanwhile extends the deadline); `false` once no deadline runs.
    /// The hold drives the pass itself because the held actor may be the Channel's last
    /// connection, and only connection cadences run it otherwise.
    pub(in crate::gameplay_transport) async fn hold_while_in_fight(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.hold_step_within(actor, session, Duration::MAX).await
    }

    /// A retried release can be hit before it acquires its transition fence.
    /// Relinquish its foreground preference only when a combat wait actually
    /// starts, retaining the existing window on a quick no-fight recheck.
    pub(in crate::gameplay_transport) async fn hold_while_in_fight_releasing_demand(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        foreground: &mut Option<crate::durability::ForegroundDemand>,
    ) -> bool {
        self.hold_step_within_with_demand(actor, session, Duration::MAX, Some(foreground))
            .await
    }

    /// A release serialized with Activity transitions must never wait for a
    /// combat deadline while holding that shared lock. This repeats the normal
    /// hold preflight, including current PvP locks, without sleeping or driving
    /// a melee pass. Refusal leaves the existing grace owner in charge.
    pub(in crate::gameplay_transport) async fn terminal_combat_pending(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let recheck = {
            let runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err()
                || runtime.player_control_facts(actor, session).is_err()
            {
                return true;
            }
            let states = self.states.spell_states.lock().await;
            let attack = self.states.attack.lock().await;
            if held_step(
                &states,
                &attack,
                actor,
                session,
                self.owner_now(),
                Duration::MAX,
            )
            .is_some()
            {
                return true;
            }
            !states.is_dead(actor) && pvp_live::tracked(&states, actor, session)
        };
        if !recheck {
            return false;
        }
        if !self.refresh_pvp_locks(actor, session).await {
            return true;
        }
        let runtime = self.runtime.lock().await;
        if runtime.owner_fence().is_err() || runtime.player_control_facts(actor, session).is_err() {
            return true;
        }
        let states = self.states.spell_states.lock().await;
        let attack = self.states.attack.lock().await;
        held_step(
            &states,
            &attack,
            actor,
            session,
            self.owner_now(),
            Duration::MAX,
        )
        .is_some()
    }

    /// One hold step of at most `limit`; `false`, without waiting, when nothing holds the actor.
    pub(in crate::gameplay_transport) async fn hold_step_within(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        limit: Duration,
    ) -> bool {
        self.hold_step_within_with_demand(actor, session, limit, None)
            .await
    }

    async fn hold_step_within_with_demand(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        limit: Duration,
        foreground: Option<&mut Option<crate::durability::ForegroundDemand>>,
    ) -> bool {
        let now = self.owner_now();
        let mut step = {
            let states = self.states.spell_states.lock().await;
            let attack = self.states.attack.lock().await;
            held_step(&states, &attack, actor, session, now, limit)
        };
        let recheck = {
            let states = self.states.spell_states.lock().await;
            !states.is_dead(actor) && pvp_live::tracked(&states, actor, session)
        };
        if step.is_none() && recheck {
            // A victim's settled death can extend this contributor's durable kill lock.
            // Recheck before release even when its cached ordinary hit lock has elapsed;
            // a session with no cached lock entry contributed to no PvP harm here.
            if !self.refresh_pvp_locks(actor, session).await {
                if let Some(demand) = foreground {
                    drop(demand.take());
                }
                tokio::time::sleep(Duration::from_millis(250).min(limit)).await;
                return true;
            }
            let states = self.states.spell_states.lock().await;
            let attack = self.states.attack.lock().await;
            step = held_step(&states, &attack, actor, session, self.owner_now(), limit);
        }
        let Some(step) = step else {
            return false;
        };
        if let Some(demand) = foreground {
            drop(demand.take());
        }
        tokio::time::sleep(step).await;
        // The source-owner cycle keeps creatures running after control loss;
        // disconnect processing must not take over a world-sized census.
        true
    }

    /// The grace wait of a lost client (§3 item 6). While the actor is held in fight, the wait
    /// runs in hold steps that drive the melee pass, so a monster can still hit it and extend the
    /// hold when its connection was the Channel's last.
    pub(in crate::gameplay_transport) async fn wait_grace(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        wait: Duration,
    ) {
        let end = tokio::time::Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return;
            }
            if !self.hold_step_within(actor, session, left).await {
                tokio::time::sleep(left).await;
                return;
            }
        }
    }
}

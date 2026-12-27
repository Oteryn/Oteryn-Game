//! LOGOUT-WIRE-1 (ARCH-KILL-REWARD-LOGOUT-1 §1.6): the `LOGOUT_INTENT` handler, its terminal
//! release, and the reconciliation of a logout whose commit was not acknowledged.

use crate::durability::HolderCheckoutRefusal;
use std::fmt::Write as _;
use std::time::Duration;
fn log_release_busy(stage: &str, refusal: Option<HolderCheckoutRefusal>) {
    let mut line = format!("event=logout_busy stage={stage}");
    if let Some(refusal) = refusal {
        let _ = write!(line, " waiter={}", refusal.waiter);
        if let Some(owner) = refusal.owner {
            let _ = write!(
                line,
                " caller={} held_ms={}",
                owner.caller,
                owner.held.as_millis(),
            );
            if let Some(trace) = owner.trace {
                let _ = write!(
                    line,
                    " holder_trace={}",
                    super::format_connection_trace(trace)
                );
            }
            if let Some(generation) = owner.connection_generation {
                let _ = write!(line, " holder_connection_generation={generation}");
            }
            if let Some(generation) = owner.lease_generation {
                let _ = write!(line, " holder_lease_generation={generation}");
            }
        } else {
            line.push_str(" caller=none");
        }
    }
    operator_event(&line);
}

use oteryn_error_codes::{FieldValue, Level, Line};
use oteryn_protocol_oteryn::logout::{LogoutResult, MAX_LOGOUT_RETRY_AFTER_MS};

use super::connection::{AdmittedSession, ControllerBinding, GraceExpiryResult};
use super::{
    AdmissionRefusal, AdmissionRetryBudget, ComposedFreshAdmission, FenceHold, ReleaseAttempt,
    TerminalRelease, UnendedSettle, operator_event,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ExactActorRef, GameSessionId, GameSessionState};
tokio::task_local! {
    static LOGOUT_COMMAND: (u64, u64);
    /// The step the running logout is in, for the line of a logout its deadline ended.
    static LOGOUT_STAGE: std::cell::Cell<&'static str>;
}

/// Name the step the running logout enters. Releases outside a logout have no stage to name.
pub(super) fn enter_logout_stage(stage: &'static str) {
    let _ = LOGOUT_STAGE.try_with(|current| current.set(stage));
}

/// Run `logout` until `deadline`. An expired logout names the step it was waiting in: its
/// outcome is unknown and the connection closes, so nothing else would say what held it.
async fn staged_logout<T>(
    deadline: tokio::time::Instant,
    logout: impl std::future::Future<Output = T>,
) -> Result<T, &'static str> {
    let logout = Box::pin(logout);
    LOGOUT_STAGE
        .scope(std::cell::Cell::new("preflight"), async move {
            let result = super::within_operation(deadline, logout).await;
            result.map_err(|_| LOGOUT_STAGE.with(std::cell::Cell::get))
        })
        .await
}

pub(super) fn with_logout_command<F: std::future::Future>(
    session_gen: u64,
    command_id: u64,
    future: F,
) -> impl std::future::Future<Output = F::Output> {
    LOGOUT_COMMAND.scope((session_gen, command_id), future)
}

/// A logout retries its own checkouts, so a holder refusal it recovered from does not count
/// against the command: parking a finished logout would run it again on an ended session and
/// drop its result. Only a logout that still answers `Busy` hands the refusal on.
pub(super) async fn settled_logout_reply(
    logout: impl std::future::Future<Output = LogoutReply>,
) -> LogoutReply {
    let (reply, refused) = Box::pin(super::observe_parking(logout)).await;
    if reply == LogoutReply::Result(LogoutResult::Busy)
        && let Some(busy) = refused
    {
        super::park_command(busy);
    }
    reply
}

/// What the connection does after one logout command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoutReply {
    /// NOLOGOUT refuses without releasing the session; capability 92 carries its text.
    NoLogout,
    /// Write this result. `Accepted` only once the terminal release has committed and the actor
    /// has left the Channel; the connection then stops reading and closes.
    Result(LogoutResult),
    /// The release outcome is unknown: no result is written and the transport
    /// closes. The control-loss lifecycle reconciles from the durable row, keeping any release
    /// fence until the outcome is known (`ControlLossResult::Terminal`).
    Unknown,
}

pub(super) struct LogoutZones {
    pub(super) no_logout: bool,
    pub(super) protection_zone: Option<bool>,
}

/// `retry_after_ms` of an in-fight refusal: the time left until `until`, rounded up to whole
/// milliseconds and within `1..=ATTACK0-RL-03`.
pub(super) fn in_fight_retry_after_ms(until_micros: u64, now_micros: u64) -> u32 {
    let left = until_micros.saturating_sub(now_micros).div_ceil(1_000);
    u32::try_from(left)
        .unwrap_or(u32::MAX)
        .clamp(1, MAX_LOGOUT_RETRY_AFTER_MS)
}
/// The `retry_after_ms` of a logout refused for a fight, or `None`. An actor whose cell is a
/// qualified protection zone is not refused, PvP block or not, as Canary's
/// `ProtocolGame::logout` (`protocolgame.cpp:1158`) checks `CONDITION_INFIGHT` (which carries
/// the pz lock) only outside `TILESTATE_PROTECTIONZONE`. Elsewhere, and on an unknown cell, a
/// live PvP block refuses, then the PvE in-fight deadline.
pub(super) fn in_fight_logout_retry(
    pvp_blocked: bool,
    pve_in_fight_until_micros: Option<u64>,
    now_micros: u64,
    in_protection_zone: Option<bool>,
) -> Option<u32> {
    if in_protection_zone == Some(true) {
        return None;
    }
    if pvp_blocked {
        return Some(1000);
    }
    pve_in_fight_until_micros.map(|until| in_fight_retry_after_ms(until, now_micros))
}
/// Own a logout fence until its result or compensation is classified. A
/// cancelled request leaves its exact token with the lost-transport owner.
struct LogoutAcknowledgement<'a> {
    owners: &'a super::FenceHolders,
    hold: FenceHold,
    finished: bool,
}

impl Drop for LogoutAcknowledgement<'_> {
    fn drop(&mut self) {
        if !self.finished && self.hold.held {
            self.hold.finish_logout = true;
            self.owners.keep(self.hold.clone());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_expired_logout_names_the_step_it_waited_in() {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
    let expired = staged_logout(deadline, async {
        enter_logout_stage("release_monk_save");
        std::future::pending::<()>().await;
    })
    .await;
    assert_eq!(expired, Err("release_monk_save"));
}

#[cfg(test)]
pub(super) async fn cancelled_logout_hands_its_fence_to_control_loss()
-> Result<(), Box<dyn std::error::Error>> {
    let session = GameSessionId::decode(&[0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])?;
    let owners = super::FenceHolders::default();
    let token = super::TransitionFence::Transition(7);
    let mut hold = FenceHold::new(session, token);
    hold.held = true;
    hold.channel_switch = true;
    let staged = tokio::sync::Notify::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
    let request = super::within_operation(deadline, async {
        let _acknowledgement = LogoutAcknowledgement {
            owners: &owners,
            hold,
            finished: false,
        };
        staged.notify_one();
        std::future::pending::<()>().await;
    });
    let (result, ()) = tokio::join!(request, async {
        staged.notified().await;
        assert!(owners.finishing_logout(session).is_none());
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
    });
    assert!(result.is_err());
    let retained = owners.finishing_logout(session).ok_or("retained logout")?;
    assert!(retained.token == token);
    assert!(retained.channel_switch);
    Ok(())
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Retained NOLOGOUT bit 3 at the current runtime position. Entry-room fixtures have
    /// no authored NOLOGOUT tiles; production bundle facts are read without spell gating.
    pub(super) fn no_logout_tile(
        &self,
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Option<bool> {
        if let Some((_, house)) = runtime.house_observer(actor).ok()? {
            return self
                .logout_zones_for_cell(
                    runtime,
                    crate::content::LogicalCell {
                        x: house.position.x,
                        y: house.position.y,
                        z: i32::from(house.position.floor),
                    },
                )
                .map(|zones| zones.no_logout);
        }
        match self.movement_cells().index() {
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_) => {
                let at = super::bundle_map_position(runtime, self.movement_cells(), actor)?;
                let flags = at.map.zone_flags(crate::map::overlay::TilePos {
                    x: u16::try_from(at.at.x).ok()?,
                    y: u16::try_from(at.at.y).ok()?,
                    floor: i8::try_from(at.at.floor).ok()?,
                })?;
                Some(flags.0)
            }
            _ => Some(false),
        }
    }

    /// §1.6: one `LOGOUT_INTENT` of the admitted session. A pending durable spell commit is
    /// `BUSY`, a running in-fight deadline is `IN_FIGHT`; otherwise the session ends at once in a
    /// `TerminalRelease::Logout`, with no grace period. Neither refusal changes the session or
    /// the actor. The in-fight read and the fence are separate steps: a hit landing between
    /// them is settled by the release's own saves, as for a closed client whose deadline just
    /// ended.
    pub(super) async fn logout_session(&self, admitted: AdmittedSession) -> LogoutReply {
        self.logout_session_as(admitted, false)
            .await
            .unwrap_or_else(|_| {
                operator_event("event=logout_busy stage=switch_lock");
                LogoutReply::Result(LogoutResult::Busy)
            })
    }

    /// `channel_switch`: the release is the safe exit of a voluntary Channel switch (chsw) and
    /// keeps the Party membership for the fresh admission into the target Channel.
    pub(super) async fn logout_session_as(
        &self,
        admitted: AdmittedSession,
        channel_switch: bool,
    ) -> Result<LogoutReply, oteryn_protocol_oteryn::channel_switch::SwitchLock> {
        let deadline = super::operation_deadline(crate::durability::ROOT_RECOVERY_WINDOW);
        staged_logout(
            deadline,
            self.logout_session_until(admitted, channel_switch),
        )
        .await
        .unwrap_or_else(|stage| {
            operator_event(&format!("event=logout_unknown stage={stage} kind=deadline"));
            Ok(LogoutReply::Unknown)
        })
    }

    async fn logout_session_until(
        &self,
        admitted: AdmittedSession,
        channel_switch: bool,
    ) -> Result<LogoutReply, oteryn_protocol_oteryn::channel_switch::SwitchLock> {
        let _trade_hold = channel_switch
            .then(|| {
                self.states
                    .player_trades
                    .hold_for_switch(admitted.game_session_id)
            })
            .transpose()?;
        let Ok(_foreground) = self.root.foreground_demand() else {
            operator_event("event=logout_busy stage=foreground_demand");
            return Ok(LogoutReply::Result(LogoutResult::Busy));
        };
        let (actor, controller) = match self.logout_preflight(admitted).await {
            Ok(proven) => proven,
            Err(reply) => return Ok(reply),
        };
        // Every activity participant must return through its durable owner
        // before the ordinary terminal release. No caller may orphan a room.
        if matches!(
            actor.runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            operator_event("event=logout_busy stage=activity_scope");
            return Ok(LogoutReply::Result(LogoutResult::Busy));
        }
        self.release_logout(admitted, actor, controller, channel_switch)
            .await
    }

    pub(super) async fn logout_preflight(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(ExactActorRef, ControllerBinding), LogoutReply> {
        let (Some(actor), Some(controller)) = (admitted.runtime_actor, admitted.controller) else {
            operator_event("event=logout_busy stage=admitted_binding");
            return Err(LogoutReply::Result(LogoutResult::Busy));
        };
        let session = admitted.game_session_id;
        let Some(zones) = self.logout_zones(actor).await else {
            operator_event("event=logout_busy stage=zones_before_reconcile");
            return Err(LogoutReply::Result(LogoutResult::Busy));
        };
        if zones.no_logout {
            operator_event("event=logout_busy stage=no_logout_zone");
            return Err(LogoutReply::NoLogout);
        }
        if self.states.newhaven_travel.held(session) {
            operator_event("event=logout_busy stage=newhaven_travel");
            return Err(LogoutReply::Result(LogoutResult::Busy));
        }
        // The retained-work recovery is the largest part of a logout; keep it on the heap.
        if !Box::pin(self.reconcile_spells_before_control_loss(actor, session)).await {
            operator_event("event=logout_busy stage=spell_reconcile");
            return Err(LogoutReply::Result(LogoutResult::Busy));
        }
        match self.refresh_pvp_locks_for_logout(actor, session).await {
            Ok(()) => {}
            Err(error) if error.is_holder_unavailable() => {
                // This preflight only reads. A missed checkout cannot have
                // released the Character or changed the combat lock.
                operator_event("event=logout_busy stage=pvp_refresh");
                return Err(LogoutReply::Result(LogoutResult::Busy));
            }
            Err(error) => {
                // Preflight has not started the terminal release. Keep the controller
                // and let the client retry once the combat state can be proved.
                operator_event(&format!(
                    "event=logout_busy stage=pvp_refresh kind={}",
                    durability_failure_kind(&error)
                ));
                return Err(LogoutReply::Result(LogoutResult::Busy));
            }
        }
        // Reconciliation can finish a retained spell relocation. Use its current cell
        // for both zone checks instead of carrying a pre-reconciliation PZ exception.
        let Some(zones) = self.logout_zones(actor).await else {
            operator_event("event=logout_busy stage=zones_after_reconcile");
            return Err(LogoutReply::Result(LogoutResult::Busy));
        };
        if zones.no_logout {
            operator_event("event=logout_busy stage=no_logout_zone");
            return Err(LogoutReply::NoLogout);
        }
        if let Some(retry_after_ms) = self
            .logout_in_fight(actor, session, zones.protection_zone)
            .await
        {
            return Err(LogoutReply::Result(LogoutResult::InFight {
                retry_after_ms,
            }));
        }
        Ok((actor, controller))
    }

    pub(super) async fn logout_zones(&self, actor: ExactActorRef) -> Option<LogoutZones> {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        let mut runtime = self.runtime.lock().await;
        // This format has no OTBM zones; retain its existing logout behavior, including
        // engineering runtimes whose synthetic content pin does not bind a map projection.
        if matches!(
            self.movement_cells().index(),
            NativeMovementCollisionIndex::Entry(_)
        ) {
            return Some(LogoutZones {
                no_logout: false,
                protection_zone: super::actor_spell::qualified_protection_zone(
                    &mut runtime,
                    self.movement_cells(),
                    actor,
                ),
            });
        }
        let position = if let Some((_, house)) = runtime.house_observer(actor).ok()? {
            crate::foundation::MovementLocalPosition {
                x: house.position.x,
                y: house.position.y,
                floor: house.position.floor,
            }
        } else {
            let position = runtime.borrow_movement_position().read(actor).ok()?;
            if position.context() != runtime.pinned_movement_context() {
                return None;
            }
            position.position()
        };
        let cell = crate::content::LogicalCell {
            x: position.x,
            y: position.y,
            z: i32::from(position.floor),
        };
        self.logout_zones_for_cell(&runtime, cell)
    }

    pub(super) fn logout_zones_for_cell(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        cell: crate::content::LogicalCell,
    ) -> Option<LogoutZones> {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        let scope = self.movement_cells().scope();
        if scope.world_id != runtime.binding().world_id()
            || scope.world_id != runtime.content_pin().world_id()
        {
            return None;
        }
        match self.movement_cells().index() {
            NativeMovementCollisionIndex::Bundle(index) => {
                use crate::map::boot::BundleCollisionIndexExt;
                use sha2::{Digest, Sha256};
                // Bundle cells inherit the entry scope's gameplay generation. The zone
                // evidence belongs to the independently pinned map, not that artifact.
                let map_revision: [u8; 32] =
                    Sha256::digest(scope.map_revision.as_str().as_bytes()).into();
                if map_revision != runtime.content_pin().map_revision_digest() {
                    return None;
                }
                // Check the bundle scope even on a tile whose mutable stack is unknown to spells.
                index.lookup(scope, cell).ok()?;
                let pos = crate::content::bundle_spell_tiles::tile_pos(cell)?;
                let (no_logout, protection_zone) = index.map().zone_flags(pos)?;
                Some(LogoutZones {
                    no_logout,
                    protection_zone: Some(protection_zone),
                })
            }
            NativeMovementCollisionIndex::Source(world) => {
                if scope.generation_digest != runtime.content_pin().server_artifact_digest() {
                    return None;
                }
                let tile = world.immutable_tile(scope, cell).ok()?;
                Some(LogoutZones {
                    no_logout: tile.source_step()?.no_logout,
                    protection_zone: Some(tile.flags().protection_zone),
                })
            }
            // The engineering fixture format has no OTBM zones.
            NativeMovementCollisionIndex::Entry(_) => Some(LogoutZones {
                no_logout: false,
                protection_zone: None,
            }),
        }
    }
    /// The `retry_after_ms` of a running in-fight deadline (ATTACK-0 §4), or `None`. A dead
    /// actor is not held, as at a closed client's release (`held_step`). The PvE deadline
    /// and the PvP block do not hold an actor standing in a protection zone
    /// (`in_fight_logout_retry`).
    pub(super) async fn logout_in_fight(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        in_protection_zone: Option<bool>,
    ) -> Option<u32> {
        let fact = self.combat_lock_fact(actor, session).await;
        in_fight_logout_retry(
            fact.pvp == super::combat_lock_fact::PvpLockSource::LiveBlocked,
            fact.pve_in_fight_until.map(|until| until.get()),
            fact.sampled_at().get(),
            in_protection_zone,
        )
    }
    /// Retry a precommit failure only after reconciliation lifts this attempt's write fence.
    /// A terminal row settles the logout and an unknown outcome keeps its fence for control loss.
    async fn release_logout(
        &self,
        admitted: AdmittedSession,
        actor: ExactActorRef,
        controller: ControllerBinding,
        channel_switch: bool,
    ) -> Result<LogoutReply, oteryn_protocol_oteryn::channel_switch::SwitchLock> {
        let session = admitted.game_session_id;
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let store = if channel_switch {
            store.with_channel_switch()
        } else {
            store
        };
        let release = TerminalRelease::Logout(controller.transport);
        enter_logout_stage("paid_quest_callbacks");
        if !self.settle_paid_quest_callbacks(session).await {
            operator_event("event=logout_busy stage=paid_quest_callbacks");
            return Ok(LogoutReply::Result(LogoutResult::Busy));
        }
        if !self.end_door_calls(session).await {
            operator_event("event=logout_busy stage=boss_door_calls");
            return Ok(LogoutReply::Result(LogoutResult::Busy));
        }
        let started = tokio::time::Instant::now();
        // The attempts leave the last window to the settlement that lifts their write fence. A
        // holder busy for the whole logout then answers `Busy`, and the player can try again.
        let deadline = super::operation_deadline(crate::durability::ROOT_RECOVERY_WINDOW);
        let release_deadline = deadline
            .checked_sub(super::COMMAND_HOLDER_WINDOW)
            .filter(|at| *at > started)
            .unwrap_or(deadline);
        let mut budget = AdmissionRetryBudget::for_command(self.root);
        budget.deadline = budget.deadline.min(release_deadline);
        // The waits for the last position leave the second half of the budget to the release.
        let mut position_wait =
            super::PositionWait::until(Some(started + super::COMMAND_HOLDER_WINDOW / 2));
        let mut attempts = 0;
        let mut settled_death = None;
        let mut retry_stage = None;
        loop {
            // Nothing is fenced yet when no transition id can be minted.
            enter_logout_stage("release_token");
            let token = {
                let mut runtime = self.runtime.lock().await;
                if attempts > 0 && budget.check_deadline().is_err() {
                    break;
                }
                if self.has_pending_paid_quest_callback(session) {
                    operator_event("event=logout_busy stage=paid_quest_pending");
                    return Ok(LogoutReply::Result(LogoutResult::Busy));
                }
                if channel_switch
                    && let Some(lock) = self.switch_encounter_lock(&runtime, actor, session)
                {
                    return Err(lock);
                }
                let Ok(token) = release.fence(&mut runtime) else {
                    operator_event("event=logout_busy stage=release_fence");
                    return Ok(LogoutReply::Result(LogoutResult::Busy));
                };
                token
            };
            let mut acknowledgement = LogoutAcknowledgement {
                owners: &self.states.fence_holders,
                hold: FenceHold::new(session, token),
                finished: false,
            };
            acknowledgement.hold.channel_switch = channel_switch;
            acknowledgement.hold.position_wait = position_wait;
            let mut kills = None;
            attempts += 1;
            #[cfg(test)]
            pause_durability_retry("before_logout_release").await;
            // The release future contains the full sequence of actor-end saves.
            // Keep it out of the enclosing logout future's stack frame.
            let attempt = Box::pin(self.release_attempt(
                &admitted,
                &store,
                release,
                &mut acknowledgement.hold,
                &mut settled_death,
                &mut kills,
            ));
            let (step, refusal) = crate::durability::observe_holder_checkout_refusal(
                crate::durability::with_holder_deadline(release_deadline, attempt),
            )
            .await;
            position_wait = acknowledgement.hold.position_wait;
            let reply = match step {
                ReleaseAttempt::Done(GraceExpiryResult::Released) => {
                    LogoutReply::Result(LogoutResult::Accepted)
                }
                // The session is not this logout's to end, and its fence is lifted.
                ReleaseAttempt::Done(GraceExpiryResult::NotApplicable) => {
                    operator_event("event=logout_busy stage=release_not_applicable");
                    LogoutReply::Result(LogoutResult::Busy)
                }
                // A refused fence, or a committed release whose actor could not be removed: the
                // lifecycle reconciles from the row.
                ReleaseAttempt::Done(GraceExpiryResult::Unknown) => {
                    operator_event("event=logout_unknown stage=release_attempt kind=unknown");
                    LogoutReply::Unknown
                }
                ReleaseAttempt::Retry(stage) => match if acknowledgement.hold.held {
                    enter_logout_stage("logout_settle");
                    self.settle_unended(&store, actor, &mut acknowledgement.hold)
                        .await
                } else {
                    // The attempt stopped before installing its write fence. It
                    // submitted no terminal release, so there is nothing to settle.
                    operator_event("event=logout_busy stage=release_retry_unfenced");
                    UnendedSettle::Lifted
                } {
                    // Retry only with this attempt's write fence lifted.
                    UnendedSettle::Lifted => {
                        retry_stage = Some((stage, refusal));
                        enter_logout_stage("release_retry_wait");
                        acknowledgement.finished = true;
                        drop(acknowledgement);
                        // A familiar save that met a busy holder keeps its exact original. Only
                        // the preflight of the next logout, or the control loss, may resolve it:
                        // each attempt here is another actor end, and all of them would refuse.
                        if self
                            .states
                            .spell_states
                            .lock()
                            .await
                            .has_retained_familiar_logout(actor, session)
                        {
                            break;
                        }
                        let remaining = budget
                            .deadline
                            .saturating_duration_since(tokio::time::Instant::now());
                        if remaining <= budget.backoff {
                            budget.backoff = super::HOLDER_RETRY_FLOOR;
                        }
                        if budget
                            .retries_unavailable(AdmissionRefusal::Unavailable)
                            .await
                        {
                            continue;
                        }
                        // Wait out any time shorter than the minimum retry delay
                        // with the write fence lifted.
                        tokio::time::sleep_until(budget.deadline).await;
                        break;
                    }
                    UnendedSettle::Terminal => {
                        match self
                            .retire_reconciled(controller.account_id, session, actor)
                            .await
                        {
                            GraceExpiryResult::Released => {
                                LogoutReply::Result(LogoutResult::Accepted)
                            }
                            _ => {
                                operator_event("event=logout_unknown stage=retire kind=unknown");
                                LogoutReply::Unknown
                            }
                        }
                    }
                    UnendedSettle::Unknown => {
                        operator_event("event=logout_unknown stage=logout_settle kind=unknown");
                        LogoutReply::Unknown
                    }
                },
                ReleaseAttempt::Unknown => {
                    operator_event("event=logout_unknown stage=release_attempt kind=unknown");
                    LogoutReply::Unknown
                }
            };
            acknowledgement.finished = !matches!(reply, LogoutReply::Unknown);
            return Ok(reply);
        }
        operator_event(&format!(
            "event=logout_busy stage=release_retry_lifted attempts={attempts} elapsed_ms={} bound_ms={}",
            started.elapsed().as_millis(),
            super::COMMAND_HOLDER_WINDOW.as_millis(),
        ));
        if let Some((stage, refusal)) = retry_stage {
            log_release_busy(stage, refusal);
        }
        Ok(LogoutReply::Result(LogoutResult::Busy))
    }
    /// Drive the original controller's terminal release before allowing
    /// its lost transport to enter ordinary reconnect recovery.
    pub(super) async fn finish_kept_logout(
        &self,
        admitted: AdmittedSession,
        controller: ControllerBinding,
    ) -> Option<super::ControlLossResult> {
        use super::ControlLossResult;
        let mut hold = self
            .states
            .fence_holders
            .finishing_logout(admitted.game_session_id)?;
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let store = if hold.channel_switch {
            store.with_channel_switch()
        } else {
            store
        };
        let Ok(retry) = AdmissionRetryBudget::for_foreground_command(self.root) else {
            return Some(ControlLossResult::Unknown);
        };
        let Ok(current) = retry
            .retry_durability("terminal_session", || {
                store.try_current_session(hold.session)
            })
            .await
        else {
            return Some(ControlLossResult::Unknown);
        };
        if current.session_state() == GameSessionState::Terminal {
            return Some(ControlLossResult::Terminal);
        }
        if current.session_state() != GameSessionState::Active
            || current.current_transport() != Some(controller.transport)
        {
            return Some(ControlLossResult::NotApplicable);
        }
        let step = self
            .release_attempt(
                &admitted,
                &store,
                TerminalRelease::Logout(controller.transport),
                &mut hold,
                &mut None,
                &mut None,
            )
            .await;
        Some(match step {
            ReleaseAttempt::Done(GraceExpiryResult::Released) => ControlLossResult::Terminal,
            _ => ControlLossResult::Unknown,
        })
    }

    /// §1.6: a session whose current row is TERMINAL when its transport loss is committed ended
    /// in a release whose acknowledgement was lost. Its actor is retired: Premium release, the
    /// exact actor slot removed, its fences forgotten. An unreadable row is `Unknown`, and the
    /// lifecycle retries behind its backoff with the fence kept.
    pub(super) async fn reconcile_terminal_session(
        &self,
        admitted: AdmittedSession,
    ) -> GraceExpiryResult {
        let (Some(actor), Some(controller)) = (admitted.runtime_actor, admitted.controller) else {
            return GraceExpiryResult::NotApplicable;
        };
        let session = admitted.game_session_id;
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let Ok(budget) = AdmissionRetryBudget::for_foreground_command(self.root) else {
            return GraceExpiryResult::Unknown;
        };
        let Ok(current) = budget
            .retry_durability("terminal_session", async || {
                store.try_current_session(session).await
            })
            .await
        else {
            return GraceExpiryResult::Unknown;
        };
        if current.session_state() != GameSessionState::Terminal {
            return GraceExpiryResult::NotApplicable;
        }
        // KILL-REWARD-COMP-1 §1.3: the ended session's marks and parked kills go, as at a seal
        // of an already terminal session.
        self.states
            .attack
            .lock()
            .await
            .kills()
            .discard_gone(session, None);
        // Another release of the session already removed the slot.
        let gone = {
            let runtime = self.runtime.lock().await;
            runtime.house_actor_state(actor, session).is_err()
                && runtime.player_control_facts(actor, session).is_err()
        };
        if gone {
            self.release_premium(controller.account_id, session);
            // This already-gone path only forgot fences; keep broader retirement cleanup separate.
            self.states.fence_holders.forget(session);
            if AdmissionRetryBudget::for_command(self.root)
                .retry_durability("account_closure", async || {
                    let absent = {
                        let runtime = self.runtime.lock().await;
                        runtime
                            .prove_player_session_absent_in(
                                session,
                                current.current_runtime_scope(),
                            )
                            .ok()
                            .flatten()
                    }
                    .ok_or(crate::durability::DurabilityError::CommitRejected)?;
                    self.root
                        .acknowledge_account_closure_offline(self.character, self.holder, absent)
                        .await
                })
                .await
                .is_err()
            {
                return GraceExpiryResult::Unknown;
            }
            return GraceExpiryResult::Released;
        }
        self.retire_reconciled(controller.account_id, session, actor)
            .await
    }
    /// §1.6: the transport of an ACTIVE session was lost after an unknown logout. The fence that
    /// logout kept is lifted under the runtime lock and its kill marks are released, so the
    /// recorded loss and its grace expiry fence and settle as for any loss.
    pub(super) async fn lift_kept_logout(&self, session: GameSessionId, actor: ExactActorRef) {
        let holds = self.states.fence_holders.take_transitions(session);
        if holds.is_empty() {
            return;
        }
        {
            let mut runtime = self.runtime.lock().await;
            for mut hold in holds {
                if self
                    .states
                    .fence_holders
                    .lift(&mut runtime, actor, &mut hold)
                    .is_err()
                {
                    self.states.fence_holders.release(&mut hold);
                }
            }
        }
        self.release_orphaned_kills(session).await;
    }
}

/// One stage of the wire command, even if its deadline is shared with earlier stages.
pub(super) struct LogoutFenceWait {
    stage: &'static str,
    session_gen: u64,
    command_id: u64,
    bound_ms: u128,
    waited: Duration,
    attempts: u64,
    checkout_missed: bool,
    last_owner: Option<&'static std::panic::Location<'static>>,
    owners: std::collections::BTreeMap<(&'static str, u32), u64>,
}

impl LogoutFenceWait {
    pub(super) fn for_budget(
        stage: &'static str,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Option<Self> {
        Self::new(stage, || {
            budget
                .deadline
                .saturating_duration_since(tokio::time::Instant::now())
        })
    }

    /// These owners bound attempts, with one fixed backoff between attempts.
    pub(super) fn for_save(stage: &'static str) -> Option<Self> {
        Self::new(stage, || {
            super::RECONCILE_BACKOFF * (super::RECONCILE_ATTEMPTS - 1)
        })
    }

    fn new(stage: &'static str, bound: impl FnOnce() -> Duration) -> Option<Self> {
        let (session_gen, command_id) = LOGOUT_COMMAND.try_with(|command| *command).ok()?;
        Some(Self {
            stage,
            session_gen,
            command_id,
            bound_ms: bound().as_nanos().div_ceil(1_000_000),
            waited: Duration::ZERO,
            attempts: 0,
            checkout_missed: false,
            last_owner: None,
            owners: Default::default(),
        })
    }

    pub(super) async fn attempt<T>(
        wait: &mut Option<Self>,
        step: impl std::future::Future<Output = T>,
    ) -> T {
        if let Some(wait) = wait {
            wait.attempts += 1;
        }
        Self::observe(wait, step).await
    }

    pub(super) async fn observe<T>(
        wait: &mut Option<Self>,
        step: impl std::future::Future<Output = T>,
    ) -> T {
        let Some(wait) = wait else {
            return step.await;
        };
        let (result, refusal) = crate::durability::observe_refused_checkout(step).await;
        wait.last_owner = refusal.flatten();
        if let Some(owner) = refusal {
            wait.checkout_missed = true;
            if let Some(owner) = owner {
                *wait.owners.entry((owner.file(), owner.line())).or_default() += 1;
            }
        }
        result
    }

    pub(super) async fn sleep_save_backoff(wait: &mut Option<Self>) {
        Self::measure_wait(wait, tokio::time::sleep(super::RECONCILE_BACKOFF)).await;
    }

    async fn measure_wait<T>(
        wait: &mut Option<Self>,
        sleep: impl std::future::Future<Output = T>,
    ) -> T {
        let started = wait.as_ref().map(|_| tokio::time::Instant::now());
        let result = sleep.await;
        if let (Some(wait), Some(started)) = (wait, started) {
            wait.waited += started.elapsed();
        }
        result
    }

    pub(super) async fn retry(
        wait: &mut Option<Self>,
        budget: &AdmissionRetryBudget<'_>,
        refusal: AdmissionRefusal,
        log_attempt: bool,
    ) -> bool {
        let started = wait.as_ref().map(|_| tokio::time::Instant::now());
        let retry = budget
            .retries_unavailable_with(refusal, || {
                if log_attempt && let Some(wait) = wait.as_ref() {
                    wait.log_attempt();
                }
            })
            .await;
        if let (Some(wait), Some(started)) = (wait.as_mut(), started) {
            wait.waited += started.elapsed();
        }
        if !retry
            && refusal == AdmissionRefusal::Unavailable
            && let Some(wait) = wait
        {
            wait.exhausted();
        }
        retry
    }

    pub(super) fn save_recovered(wait: Option<Self>) {
        Self::recovered(wait.filter(|wait| wait.checkout_missed));
    }

    pub(super) fn save_exhausted(wait: Option<Self>) {
        if let Some(wait) = wait.filter(|wait| wait.checkout_missed) {
            wait.exhausted();
        }
    }

    fn log_attempt(&self) {
        let trace =
            super::connection::diagnostic_connection_trace().map(super::format_connection_trace);
        let owner = self.last_owner.map_or_else(
            || "unknown".to_owned(),
            |site| format!("{}:{}", site.file(), site.line()),
        );
        let line = Line::new(Level::Warn, "gameplay_transport", "holder_checkout_retry")
            .trace(trace.as_deref().unwrap_or("unknown"))
            .field("command_id", FieldValue::U64(self.command_id))
            .field("stage", FieldValue::Token("logout.rs-retry_durability"))
            .field("attempt", FieldValue::U64(self.attempts))
            .field("waited_ms", FieldValue::U64(self.waited.as_millis() as u64))
            .field("bound_ms", FieldValue::U64(self.bound_ms as u64))
            .field("owner", FieldValue::Owned(owner));
        oteryn_error_codes::emit("oteryn-game-server", &line);
    }

    fn exhausted(&self) {
        self.log(Line::new(
            Level::Warn,
            "gameplay_transport",
            "logout_fence_exhausted",
        ));
    }

    pub(super) fn recovered(wait: Option<Self>) {
        if let Some(wait) = wait
            && wait.attempts > 1
        {
            wait.log(Line::new(
                Level::Warn,
                "gameplay_transport",
                "logout_fence_recovered",
            ));
        }
    }

    fn log(&self, line: Line<'_>) {
        let dominant_owner = self
            .owners
            .iter()
            .max_by_key(|(_, count)| *count)
            .map_or_else(
                || "unknown".to_owned(),
                |((file, line), _)| format!("{file}:{line}"),
            );
        let trace =
            super::connection::diagnostic_connection_trace().map(super::format_connection_trace);
        let line = line
            .trace(trace.as_deref().unwrap_or("unknown"))
            .session_gen(self.session_gen)
            .field("command_id", FieldValue::U64(self.command_id))
            .field("stage", FieldValue::Token(self.stage))
            .field("waited_ms", FieldValue::U64(self.waited.as_millis() as u64))
            .field("attempts", FieldValue::U64(self.attempts))
            .field("bound_ms", FieldValue::U64(self.bound_ms as u64))
            .field("dominant_owner", FieldValue::Owned(dominant_owner));
        oteryn_error_codes::emit("oteryn-game-server", &line);
    }
}

#[cfg(test)]
pub(super) type RetryBarrier = std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;

#[cfg(test)]
pub(super) struct DurabilityRetryAttempts {
    pub(super) second_attempt_started: tokio::sync::Notify,
    pub(super) attempts: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static DURABILITY_RETRY_BARRIER:
        (&'static str, std::cell::Cell<Option<RetryBarrier>>);
    pub(super) static DURABILITY_RETRY_ATTEMPTS:
        (&'static str, std::sync::Arc<DurabilityRetryAttempts>);
}

#[cfg(test)]
pub(super) async fn pause_durability_retry(stage: &str) {
    if let Ok(Some(barrier)) = DURABILITY_RETRY_BARRIER.try_with(|(target, barrier)| {
        if *target == stage {
            barrier.take()
        } else {
            None
        }
    }) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
}

impl AdmissionRetryBudget<'_> {
    /// Retry an aborted preflight after its transaction has returned the holder.
    pub(super) async fn retry_preflight<T, F, Fut>(
        &self,
        stage: &'static str,
        mut step: F,
    ) -> Result<T, crate::durability::DurabilityError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, crate::durability::DurabilityError>>,
    {
        use crate::durability::{DurabilityError, SqlxFailureClass};
        loop {
            match self.retry_durability(stage, &mut step).await {
                Err(error @ DurabilityError::Database(SqlxFailureClass::RetryableStatement)) => {
                    #[cfg(test)]
                    pause_durability_retry(stage).await;
                    if !self.retry_holder || !self.retries_changed_snapshot().await {
                        return Err(error);
                    }
                }
                result => return result,
            }
        }
    }

    /// Retry only a holder acquisition failure. Storage and ambiguous commit failures
    /// retain their original outcome; neither is evidence that replay is safe.
    /// Each attempt returns its own future, without borrowing mutable callback
    /// state, so the retry remains usable from boxed Send activity futures.
    pub(super) async fn retry_durability<T, F, Fut>(
        &self,
        stage: &'static str,
        mut step: F,
    ) -> Result<T, crate::durability::DurabilityError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, crate::durability::DurabilityError>>,
    {
        let mut wait = LogoutFenceWait::for_budget(stage, self);
        #[cfg(test)]
        let mut attempt_in_call = 0usize;
        loop {
            #[cfg(test)]
            {
                attempt_in_call += 1;
                DURABILITY_RETRY_ATTEMPTS
                    .try_with(|(target, probe)| {
                        if *target == stage {
                            probe
                                .attempts
                                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            // Attempt 2 of this one call, not a new retry_durability call.
                            if attempt_in_call == 2 {
                                probe.second_attempt_started.notify_one();
                            }
                        }
                    })
                    .ok();
            }
            match LogoutFenceWait::attempt(&mut wait, step()).await {
                Ok(value) => {
                    LogoutFenceWait::recovered(wait);
                    return Ok(value);
                }
                Err(error) => {
                    #[cfg(test)]
                    if error.is_holder_unavailable() {
                        pause_durability_retry(stage).await;
                    }
                    if !self.retry_holder && error.is_holder_unavailable() {
                        return Err(error);
                    }
                    if error.is_holder_unavailable()
                        && LogoutFenceWait::retry(
                            &mut wait,
                            self,
                            AdmissionRefusal::Unavailable,
                            true,
                        )
                        .await
                    {
                        continue;
                    }
                    operator_event(&format!(
                        "event=session_durability_failed stage={stage} kind={}",
                        durability_failure_kind(&error)
                    ));
                    return Err(error);
                }
            }
        }
    }
}

pub(super) fn durability_failure_kind(error: &crate::durability::DurabilityError) -> &'static str {
    use crate::durability::DurabilityError;
    match error {
        DurabilityError::RootNotReady | DurabilityError::HolderBusy(_) => "holder_busy",
        DurabilityError::Database(_)
        | DurabilityError::Migration(_)
        | DurabilityError::SchemaIncompatible(_) => "storage",
        DurabilityError::RootPassDeadlineExceeded | DurabilityError::CommitTransactionTimeout => {
            "deadline"
        }
        DurabilityError::CommitOutcomeUnknown => "commit_unknown",
        DurabilityError::SessionUseAuthorization(_) | DurabilityError::CommitRejected => {
            "authority"
        }
        DurabilityError::InvalidStoredState
        | DurabilityError::InvalidConfiguration
        | DurabilityError::AdmissionGameSessionLedgerExhausted => "invalid_state",
        DurabilityError::Unavailable | DurabilityError::RootTaskFailed => "unavailable",
    }
}

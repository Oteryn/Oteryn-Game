//! Core part of `gameplay_transport::logout`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionRefusal;
use super::AdmissionRetryBudget;
use super::operator_event;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_error_codes::FieldValue;
use oteryn_error_codes::Level;
use oteryn_error_codes::Line;
use oteryn_protocol_oteryn::logout::{LogoutResult, MAX_LOGOUT_RETRY_AFTER_MS};
use std::time::Duration;

tokio::task_local! {
    pub static LOGOUT_COMMAND: (u64, u64);
    /// The step the running logout is in, for the line of a logout its deadline ended.
    pub static LOGOUT_STAGE: std::cell::Cell<&'static str>;
}

/// One stage of the wire command, even if its deadline is shared with earlier stages.
pub struct LogoutFenceWait {
    pub stage: &'static str,
    pub session_gen: u64,
    pub command_id: u64,
    bound_ms: u128,
    waited: Duration,
    pub attempts: u64,
    checkout_missed: bool,
    last_owner: Option<&'static std::panic::Location<'static>>,
    pub owners: std::collections::BTreeMap<(&'static str, u32), u64>,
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
    pub fn for_save(stage: &'static str) -> Option<Self> {
        Self::new(stage, || {
            super::RECONCILE_BACKOFF * (super::RECONCILE_ATTEMPTS - 1)
        })
    }

    pub fn new(stage: &'static str, bound: impl FnOnce() -> Duration) -> Option<Self> {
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

    pub async fn attempt<T>(
        wait: &mut Option<Self>,
        step: impl std::future::Future<Output = T>,
    ) -> T {
        if let Some(wait) = wait {
            wait.attempts += 1;
        }
        Self::observe(wait, step).await
    }

    pub async fn observe<T>(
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

    pub async fn sleep_save_backoff(wait: &mut Option<Self>) {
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

    pub async fn retry(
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

    pub fn save_recovered(wait: Option<Self>) {
        Self::recovered(wait.filter(|wait| wait.checkout_missed));
    }

    pub fn save_exhausted(wait: Option<Self>) {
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

    pub fn recovered(wait: Option<Self>) {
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

#[cfg(any(test, feature = "test-support"))]
pub type RetryBarrier = std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;

#[cfg(any(test, feature = "test-support"))]
pub struct DurabilityRetryAttempts {
    pub second_attempt_started: tokio::sync::Notify,
    pub attempts: std::sync::atomic::AtomicUsize,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static DURABILITY_RETRY_BARRIER:
        (&'static str, std::cell::Cell<Option<RetryBarrier>>);
    pub static DURABILITY_RETRY_ATTEMPTS:
        (&'static str, std::sync::Arc<DurabilityRetryAttempts>);
}

#[cfg(any(test, feature = "test-support"))]
pub async fn pause_durability_retry(stage: &str) {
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
    pub async fn retry_preflight<T, F, Fut>(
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
                    #[cfg(any(test, feature = "test-support"))]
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
    pub async fn retry_durability<T, F, Fut>(
        &self,
        stage: &'static str,
        mut step: F,
    ) -> Result<T, crate::durability::DurabilityError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, crate::durability::DurabilityError>>,
    {
        let mut wait = LogoutFenceWait::for_budget(stage, self);
        #[cfg(any(test, feature = "test-support"))]
        let mut attempt_in_call = 0usize;
        loop {
            #[cfg(any(test, feature = "test-support"))]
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
                    #[cfg(any(test, feature = "test-support"))]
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

pub fn durability_failure_kind(error: &crate::durability::DurabilityError) -> &'static str {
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

pub struct LogoutZones {
    pub no_logout: bool,
    pub protection_zone: Option<bool>,
}

impl AdmissionOwners<'_, '_, '_> {
    /// Retained NOLOGOUT bit 3 at the current runtime position. Entry-room fixtures have
    /// no authored NOLOGOUT tiles; production bundle facts are read without spell gating.
    pub fn no_logout_tile(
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
                let at = super::bundle_map_position::bundle_map_position(
                    runtime,
                    self.movement_cells(),
                    actor,
                )?;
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

    pub fn logout_zones_for_cell(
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
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn logout_zones(&self, actor: ExactActorRef) -> Option<LogoutZones> {
        self.logout_zones_in(&mut *self.runtime.lock().await, actor)
    }

    /// [`Self::logout_zones`] for a caller that holds the runtime lock.
    pub fn logout_zones_in(
        &self,
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Option<LogoutZones> {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        // This format has no OTBM zones; retain its existing logout behavior, including
        // engineering runtimes whose synthetic content pin does not bind a map projection.
        if matches!(
            self.movement_cells().index(),
            NativeMovementCollisionIndex::Entry(_)
        ) {
            return Some(LogoutZones {
                no_logout: false,
                protection_zone: super::actor_spell::qualified_protection_zone(
                    runtime,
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
        self.logout_zones_for_cell(runtime, cell)
    }
}

/// `retry_after_ms` of an in-fight refusal: the time left until `until`, rounded up to whole
/// milliseconds and within `1..=ATTACK0-RL-03`.
pub fn in_fight_retry_after_ms(until_micros: u64, now_micros: u64) -> u32 {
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
pub fn in_fight_logout_retry(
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

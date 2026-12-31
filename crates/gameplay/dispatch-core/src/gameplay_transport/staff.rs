//! Logged-in transport for signed operators. Negotiation carries bytes, never authority.

use super::connection::AdmittedSession;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::staff as wire;

pub fn trusted_clock() -> Option<(u64, u64)> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(now) = test_clock::get() {
        return now;
    }
    let time = crate::premium::clock::system_trusted_now()?;
    Some((
        u64::try_from(time.lower_us()).ok()? / 1000,
        u64::try_from(time.upper_us()).ok()? / 1000,
    ))
}

pub fn staff_mute_end_is_active(ends_at: u64) -> bool {
    ends_at != 0 && trusted_clock().is_none_or(|(lower, _)| ends_at > lower)
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_clock {
    // Each PG scenario owns a current-thread runtime on its own OS thread.
    // A missing/future clock in one scenario must not affect another fixture.
    use std::cell::Cell;
    thread_local! {
        static NOW: Cell<Option<Option<(u64, u64)>>> = const { Cell::new(None) };
        static ENFORCEMENT: Cell<Option<bool>> = const { Cell::new(None) };
    }
    pub fn set(now: Option<(u64, u64)>) {
        NOW.set(Some(now));
    }
    pub fn get() -> Option<Option<(u64, u64)>> {
        NOW.get()
    }
    pub fn set_enforcement(enabled: bool) {
        ENFORCEMENT.set(Some(enabled));
    }
    pub fn enforcement() -> Option<bool> {
        ENFORCEMENT.get()
    }
    #[test]
    fn staff_test_clock_overrides_are_isolated_between_scenarios() {
        let available = std::thread::spawn(|| {
            set(Some((1, 1)));
            let unavailable = std::thread::spawn(|| {
                assert_eq!(get(), None);
                set(None);
                assert_eq!(get(), Some(None));
            });
            assert!(unavailable.join().is_ok());
            assert_eq!(get(), Some(Some((1, 1))));
        });
        assert!(available.join().is_ok());
        assert_eq!(get(), None);
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn observe_staff_mute(&self, session: GameSessionId) -> Option<bool> {
        use crate::durability::{DurabilityError, SqlxFailureClass};

        if !self.root.staff_moderation_configured() || self.states.owner_copies.unmuted(session) {
            return Some(false);
        }
        super::AdmissionRetryBudget::for_root(&session, self.root)
            .retry_command_guard(async || {
                self.staff_mute_end_once(session)
                    .await
                    .map_err(|error| match error {
                        DurabilityError::Database(SqlxFailureClass::RetryableStatement) => {
                            DurabilityError::RootNotReady
                        }
                        error => error,
                    })
            })
            .await
            .ok()
            .flatten()
            .map(staff_mute_end_is_active)
    }

    pub async fn staff_mute_end_once(
        &self,
        session: GameSessionId,
    ) -> Result<Option<u64>, crate::durability::DurabilityError> {
        let Some(fence) =
            super::character_gameplay_fence::current_once(self, session, false).await?
        else {
            return Ok(None);
        };
        self.root
            .staff_mute_for_session(self.character, self.holder, fence.item_fence())
            .await
    }
}

/// A storage failure never becomes a terminal rejection of a possibly committed action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaffReply {
    Rejected,
    Result(Vec<u8>),
    Unknown,
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn execute_staff(
        &self,
        admitted: AdmittedSession,
        receipt: bool,
        payload: &[u8],
    ) -> StaffReply {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_STAFF_V1)
        {
            return StaffReply::Rejected;
        }
        let Some((envelope, fence, actor)) = (|| {
            Some((
                wire::decode_envelope(payload).ok()?,
                admitted.item_fence?,
                admitted.runtime_actor?,
            ))
        })() else {
            return StaffReply::Rejected;
        };
        {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if runtime.owner_fence().is_err()
                || admitted.world_id != binding.world_id()
                || Some(admitted.channel_id) != binding.channel_id()
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || !runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|f| f.control_loss.is_none())
                || fence.game_session_id != admitted.game_session_id
                || fence.connection_generation.get() != admitted.continuity.connection_generation
            {
                return StaffReply::Rejected;
            }
        }
        match self
            .root
            .submit_staff(
                self.character,
                self.holder,
                fence,
                envelope,
                receipt,
                trusted_clock,
            )
            .await
        {
            Ok(Some(bytes)) => StaffReply::Result(bytes),
            Ok(None) => StaffReply::Rejected,
            Err(error) => {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("GM_TEST_STORAGE_ERROR {error:?}");
                let _ = error;
                StaffReply::Unknown
            }
        }
    }

    pub async fn staff_muted(&self, session: GameSessionId) -> bool {
        self.staff_only_mute_wait(session, true).await.is_some()
    }

    pub async fn staff_only_mute_wait(
        &self,
        session: GameSessionId,
        extend_wait_with_spam: bool,
    ) -> Option<u32> {
        // All booted nodes enforce DB truth, including nodes without operator trust.
        // The read of the whole Channel answers for a Character without any mute.
        if !self.root.staff_moderation_configured() || self.states.owner_copies.unmuted(session) {
            return None;
        }
        let staff_wait = match super::AdmissionRetryBudget::for_command(self.root)
            .retry_command_guard(async || self.staff_mute_end_once(session).await)
            .await
        {
            Ok(Some(0)) => None,
            Ok(Some(until)) => match trusted_clock() {
                Some((lower, _)) if until <= lower => None,
                Some((lower, _)) => Some(
                    u32::try_from((until - lower).div_ceil(1000))
                        .unwrap_or(u32::MAX)
                        .clamp(1, oteryn_protocol_oteryn::chat::MAX_CHAT_WAIT_SECONDS),
                ),
                None => Some(1),
            },
            _ => Some(1),
        };
        if !extend_wait_with_spam {
            return staff_wait;
        }
        staff_wait.map(|wait| {
            wait.max(
                self.states
                    .chat
                    .active_mute_wait(session, self.owner_now())
                    .unwrap_or(0),
            )
        })
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn staff_mute_wait(&self, session: GameSessionId) -> Option<u32> {
        self.chat_mute_wait(session, true).await
    }
    pub async fn private_channel_mute_wait(&self, session: GameSessionId) -> Option<u32> {
        self.chat_mute_wait(session, false).await
    }
    async fn chat_mute_wait(
        &self,
        session: GameSessionId,
        extend_staff_wait_with_spam: bool,
    ) -> Option<u32> {
        let mut platform_wait = None;
        if platform_enforcement_enabled(self.states.platform_enforcement_enabled)
            && !self.states.owner_copies.unmuted(session)
        {
            use super::connection::AdmissionRefusal;
            use crate::durability::DurabilityError;
            let read = async {
                let retry = super::AdmissionRetryBudget::for_foreground_command(self.root).ok()?;
                retry
                    .retry_unavailable(async || {
                        self.root
                            .platform_mute_for_session(self.character, session)
                            .await
                            .map_err(|error| match error {
                                error
                                    if error.is_holder_unavailable()
                                        || matches!(error, DurabilityError::Unavailable)
                                        || matches!(error, DurabilityError::Database(_))
                                        || matches!(
                                            error,
                                            DurabilityError::RootPassDeadlineExceeded
                                        ) =>
                                {
                                    AdmissionRefusal::Unavailable
                                }
                                _ => AdmissionRefusal::Rejected,
                            })
                    })
                    .await
                    .ok()
            }
            .await;
            // No failure is cached. The next chat command retries current truth.
            platform_wait = read
                .unwrap_or(Some(1))
                .map(|wait| wait.clamp(1, oteryn_protocol_oteryn::chat::MAX_CHAT_WAIT_SECONDS));
        }
        let staff_wait = self
            .staff_only_mute_wait(session, extend_staff_wait_with_spam)
            .await;
        match (staff_wait, platform_wait) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}

pub fn platform_enforcement_enabled(serving_enabled: bool) -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(enabled) = test_clock::enforcement() {
        return enabled;
    }
    serving_enabled
}

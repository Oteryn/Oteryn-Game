//! Core part of `gameplay_transport::composed_admission::premium`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::BundleCollisionIndexExt;
use super::*;
use crate::durability::fresh_admission::FreshAdmissionCheck;
use crate::durability::fresh_admission::FreshAdmissionDecision;
use oteryn_protocol_oteryn::premium_refusal::PremiumTriggerKind;

impl AdmissionOwners<'_, '_, '_> {
    /// PREM-1b: start (or wake) the account's Premium pulls for `session`.
    pub fn admit_premium(&self, account_id: [u8; 16], session: GameSessionId) {
        let mut sessions = self
            .states
            .premium_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sessions.admit(account_id, session);
        self.premium.admit(account_id);
    }

    /// PREM-1b (D476): `session` is over; the account's Premium pulls stop only when no other
    /// session of the account holds them. Decided under the same lock as admission, so a
    /// successor admitted before a late release keeps its pulls.
    /// Keep this here: the non-moved refresher must release under the registration lock.
    pub fn release_premium(&self, account_id: [u8; 16], session: GameSessionId) {
        let mut sessions = self
            .states
            .premium_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if sessions.release(account_id, session) {
            self.premium.release(account_id);
        }
    }
}

/// A pending authenticated entry holds a pull registration, but no gameplay authority. Drop
/// releases it on refusal, timeout or cancellation without cancelling another session's pulls.
pub struct PremiumEntry<'a> {
    sessions: &'a std::sync::Mutex<PremiumSessions>,
    refresher: &'a crate::premium::refresh::PremiumRefresher,
    account: [u8; 16],
    session: GameSessionId,
    retained: bool,
}

impl PremiumEntry<'_> {
    pub fn retain(mut self) {
        self.retained = true;
    }
}

impl Drop for PremiumEntry<'_> {
    fn drop(&mut self) {
        if !self.retained {
            let mut sessions = self
                .sessions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if sessions.release(self.account, self.session) {
                self.refresher.release(self.account);
            }
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// The deciding transaction already runs this owner predicate under its admission locks.
    /// Carry a live PREM-1 view into it too, so waiting for reservation/DB locks cannot reuse
    /// Premium that expired after the fail-fast check. The activation latch is settled first
    /// by `begin_premium_channel_entry`; an absent coordinator stays closed.
    pub fn channel_entry_check(
        &self,
        account: [u8; 16],
        capabilities: crate::durability::fresh_admission::CurrentCapabilityCheck,
    ) -> FreshAdmissionCheck {
        if !self.premium_only {
            return capabilities.into();
        }
        let premium = self
            .premium_coordinator
            .map(|coordinator| coordinator.view(account));
        #[cfg(any(test, feature = "test-support"))]
        let after_premium_refusal = FRESH_COMMIT_START_BARRIER
            .try_with(|barrier| barrier.after_premium_refusal.clone())
            .ok()
            .flatten();
        FreshAdmissionCheck::new(move |scope, generation, policy| {
            let allowed = premium
                .as_ref()
                .is_some_and(|view| view.premium_gate().require().is_ok());
            if !allowed {
                #[cfg(any(test, feature = "test-support"))]
                if let Some(renew) = &after_premium_refusal {
                    renew();
                }
                return FreshAdmissionDecision::PremiumRequired(
                    PremiumTriggerKind::PremiumOnlyChannel,
                );
            }
            capabilities(scope, generation, policy).into()
        })
    }

    /// PREMCHAN: authenticated first entry may need its first PREM-1 snapshot. Reuse the one
    /// account puller and its registration owner; never create a second Premium source. The
    /// two-second wait (PREMCHAN-RL-02) fits inside the existing entry deadline. Missing,
    /// expired, revoked, uncertain or not-yet-delivered Premium all remain closed.
    pub async fn begin_premium_channel_entry(
        &self,
        account: [u8; 16],
        session: GameSessionId,
    ) -> Result<Option<PremiumEntry<'_>>, AdmissionRefusal> {
        if !self.premium_only {
            return Ok(None);
        }
        let entry = self.register_pending_premium(account, session);
        let wait = async {
            loop {
                if self.premium_gate(account).await.require().is_ok() {
                    return;
                }
                // PREMCHAN-RL-03: bounded local observations; no extra HTTP pull per poll.
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), wait)
            .await
            .map_err(|_| {
                AdmissionRefusal::PremiumRequired(PremiumTriggerKind::PremiumOnlyChannel)
            })?;
        Ok(Some(entry))
    }

    /// First-time waiters may have no local evidence. Share the account's
    /// existing pull, and release the temporary registration on every exit.
    pub async fn queue_premium_current(
        &self,
        account: [u8; 16],
        session: GameSessionId,
        deadline: tokio::time::Instant,
    ) -> bool {
        let deadline = deadline.min(tokio::time::Instant::now() + Duration::from_secs(2));
        tokio::time::timeout_at(deadline, async {
            if self.premium_gate(account).await.premium_current() {
                return true;
            }
            let _entry = self.register_pending_premium(account, session);
            let _ = self.premium.refresh_on_demand(account).await;
            self.premium_gate(account).await.premium_current()
        })
        .await
        .unwrap_or(false)
    }

    pub fn register_pending_premium(
        &self,
        account: [u8; 16],
        session: GameSessionId,
    ) -> PremiumEntry<'_> {
        self.admit_premium(account, session);
        PremiumEntry {
            sessions: &self.states.premium_sessions,
            refresher: &self.premium,
            account,
            session,
            retained: false,
        }
    }
}

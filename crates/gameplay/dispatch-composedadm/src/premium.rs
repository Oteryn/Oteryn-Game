use oteryn_gameplay_dispatch_core::{
    GameSessionId, composedadm_seam::PremiumRegistrations, connection::AdmissionRefusal,
};
use oteryn_gameplay_social::premium::refresh::PremiumRefresher;
use std::{sync::Mutex, time::Duration};

/// A pending authenticated entry holds a pull registration, but no gameplay authority. Drop
/// releases it on refusal, timeout or cancellation without cancelling another session's pulls.
pub struct PremiumEntry<'a, S: PremiumRegistrations> {
    sessions: &'a Mutex<S>,
    refresher: &'a PremiumRefresher,
    account: [u8; 16],
    session: GameSessionId,
    retained: bool,
}

impl<S: PremiumRegistrations> PremiumEntry<'_, S> {
    pub fn retain(mut self) {
        self.retained = true;
    }
}

impl<S: PremiumRegistrations> Drop for PremiumEntry<'_, S> {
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

/// PREMCHAN: authenticated first entry may need its first PREM-1 snapshot. Reuse the one
/// account puller and its registration owner; never create a second Premium source. The
/// two-second wait (PREMCHAN-RL-02) fits inside the existing entry deadline. Missing,
/// expired, revoked, uncertain or not-yet-delivered Premium all remain closed.
pub async fn begin_premium_channel_entry<'a, S: PremiumRegistrations>(
    sessions: &'a Mutex<S>,
    refresher: &'a PremiumRefresher,
    premium_only: bool,
    account: [u8; 16],
    session: GameSessionId,
    premium_current: impl AsyncFn([u8; 16]) -> bool,
) -> Result<Option<PremiumEntry<'a, S>>, AdmissionRefusal> {
    if !premium_only {
        return Ok(None);
    }
    admit_premium(sessions, refresher, account, session);
    let entry = PremiumEntry {
        sessions,
        refresher,
        account,
        session,
        retained: false,
    };
    let wait = async {
        loop {
            if premium_current(account).await {
                return;
            }
            // PREMCHAN-RL-03: bounded local observations; no extra HTTP pull per poll.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(2), wait)
        .await
        .map_err(|_| AdmissionRefusal::PremiumRequired)?;
    Ok(Some(entry))
}

/// PREM-1b: start (or wake) the account's Premium pulls for `session`.
pub fn admit_premium(
    sessions: &Mutex<impl PremiumRegistrations>,
    refresher: &PremiumRefresher,
    account_id: [u8; 16],
    session: GameSessionId,
) {
    let mut sessions = sessions
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    sessions.admit(account_id, session);
    refresher.admit(account_id);
}

/// PREM-1b (D476): `session` is over; the account's Premium pulls stop only when no other
/// session of the account holds them. Decided under the same lock as admission, so a
/// successor admitted before a late release keeps its pulls.
/// Release the refresher under the registration lock.
pub fn release_premium(
    sessions: &Mutex<impl PremiumRegistrations>,
    refresher: &PremiumRefresher,
    account_id: [u8; 16],
    session: GameSessionId,
) {
    let mut sessions = sessions
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if sessions.release(account_id, session) {
        refresher.release(account_id);
    }
}

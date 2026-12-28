//! Core part of `gameplay_transport::arena_match`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod portal_step;

use crate::durability::arena_match::MatchState;
use crate::durability::arena_match::donor;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

#[derive(Default)]
pub struct Matches {
    pub command: tokio::sync::Mutex<()>,
    pub live: Mutex<HashMap<GameSessionId, LiveMatch>>,
    pub victory_poll: Mutex<Option<(u64, u64)>>,
    pub relocation_cursor: Mutex<Option<crate::domain::CharacterId>>,
    /// The sessions of the last poll that found no lease, and when it read.
    pub quiet: Mutex<Option<(Vec<GameSessionId>, std::time::Instant)>>,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture_pit_ms: std::sync::atomic::AtomicU64,
}

impl Matches {
    /// An arena without a fight is read again after this, or at once when a
    /// session arrives or leaves or an arena command runs.
    const QUIET_POLL: std::time::Duration = std::time::Duration::from_secs(10);

    pub fn wake_poll(&self) {
        if let Ok(mut quiet) = self.quiet.lock() {
            *quiet = None;
        }
    }

    /// Whether the last poll still answers for these sessions.
    pub fn poll_is_quiet(&self, positioned: &[GameSessionId]) -> bool {
        self.live.lock().is_ok_and(|live| live.is_empty())
            && self.quiet.lock().is_ok_and(|quiet| {
                quiet.as_ref().is_some_and(|(sessions, read)| {
                    sessions == positioned && read.elapsed() < Self::QUIET_POLL
                })
            })
    }
    pub fn pit_millis(&self) -> i64 {
        #[cfg(any(test, feature = "test-support"))]
        {
            let fixture = self
                .fixture_pit_ms
                .load(std::sync::atomic::Ordering::Relaxed);
            if let Ok(millis) = i64::try_from(fixture)
                && (1..=i64::from(donor::PIT_SECONDS) * 1000).contains(&millis)
            {
                return millis;
            }
        }
        i64::from(donor::PIT_SECONDS) * 1000
    }
}

#[derive(Clone)]
pub struct LiveMatch {
    pub actor: ExactActorRef,
    pub opponent: Option<ExactActorRef>,
    pub state: MatchState,
    pub deadline: Instant,
}

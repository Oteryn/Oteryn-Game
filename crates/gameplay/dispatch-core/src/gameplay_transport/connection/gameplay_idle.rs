//! Core part of `gameplay_transport::connection::gameplay_idle`, moved unchanged from `oteryn-gameplay-dispatch`.

use serde::Deserialize;
use tokio::time::Instant;

/// Node-configured inactivity thresholds, measured on the server's monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GameplayIdlePolicy {
    pub warning_after_ms: u64,
    pub removal_after_ms: u64,
}

impl Default for GameplayIdlePolicy {
    fn default() -> Self {
        Self {
            warning_after_ms: 15 * 60 * 1_000,
            removal_after_ms: 16 * 60 * 1_000,
        }
    }
}

/// Carried with the existing session continuity so transport replacement is not activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameplayIdleState {
    since: Option<Instant>,
    warned: bool,
    training: bool,
}

impl GameplayIdleState {
    pub const FRESH: Self = Self {
        since: None,
        warned: false,
        training: false,
    };

    pub fn activity(&mut self, now: Instant) {
        self.since = Some(now);
        self.warned = false;
    }

    pub fn training(&mut self, now: Instant, training: bool) {
        if self.since.is_none() || training || self.training {
            self.activity(now);
        }
        self.training = training;
    }

    pub fn elapsed(&self, now: Instant) -> std::time::Duration {
        self.since.map_or(std::time::Duration::ZERO, |since| {
            now.saturating_duration_since(since)
        })
    }

    /// Read the existing monotonic source; projections never refresh it.
    pub const fn last_activity(&self) -> Option<Instant> {
        self.since
    }

    pub fn warning_due(&mut self, now: Instant, policy: GameplayIdlePolicy) -> bool {
        if !self.training
            && !self.warned
            && self.elapsed(now) >= std::time::Duration::from_millis(policy.warning_after_ms)
        {
            self.warned = true;
            true
        } else {
            false
        }
    }
}

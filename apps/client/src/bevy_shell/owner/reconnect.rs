//! When the client returns to the game by itself after a lost connection.
use crate::GameplayEntryError;
use oteryn_platform_client::native_login::PublicClass;
use std::time::{Duration, Instant};

/// No attempt starts later than this after the loss. The server keeps the lost character for
/// 60 s, longer in a fight, and a restarted server needs its own time.
const LIMIT: Duration = Duration::from_secs(300);
/// The least time from one automatic attempt to the first one after the next loss, so a session
/// that drops as soon as it joins is not re-entered in a tight loop.
const SPACING: Duration = Duration::from_secs(60);

const fn delay(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 => 3,
        1 => 5,
        2 => 10,
        _ => 15,
    })
}

struct Run {
    deadline: Instant,
    failures: u32,
    /// The next attempt; `None` while one runs.
    due: Option<Instant>,
    shown: Option<u64>,
}

pub(super) enum Step {
    /// Nothing is due and the shown countdown is current.
    Idle,
    /// The countdown changed to this many seconds.
    Wait(u64),
    Attempt,
    /// The time for a reconnect is up; a due attempt did not start in it.
    Expired,
}

/// The attempts after one lost connection. It holds times only, no session material.
#[derive(Default)]
pub(super) struct Schedule {
    run: Option<Run>,
    last_attempt: Option<Instant>,
}

impl Schedule {
    pub(super) fn connection_lost(&mut self, now: Instant) {
        let first = now + delay(0);
        self.run = Some(Run {
            deadline: now + LIMIT,
            failures: 0,
            due: Some(
                self.last_attempt
                    .map_or(first, |last| first.max(last + SPACING)),
            ),
            shown: None,
        });
    }

    pub(super) fn waiting(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.due.is_some())
    }

    /// A settled admission, Cancel or a sign-out ends the run.
    pub(super) fn stop(&mut self) {
        self.run = None;
    }

    pub(super) fn poll(&mut self, now: Instant) -> Step {
        let Some(run) = &mut self.run else {
            return Step::Idle;
        };
        let Some(due) = run.due else {
            return Step::Idle;
        };
        // A client that was paused can come back long after the attempt was due.
        if now > run.deadline {
            self.run = None;
            return Step::Expired;
        }
        if now >= due {
            run.due = None;
            run.shown = None;
            self.last_attempt = Some(now);
            return Step::Attempt;
        }
        let left = due - now;
        let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        if run.shown.replace(seconds) == Some(seconds) {
            Step::Idle
        } else {
            Step::Wait(seconds)
        }
    }

    /// Books the next attempt of a running reconnect; `false` ends it.
    pub(super) fn attempt_failed(&mut self, error: &GameplayEntryError, now: Instant) -> bool {
        let Some(mut run) = self.run.take() else {
            return false;
        };
        run.failures = run.failures.saturating_add(1);
        let due = now + delay(run.failures);
        if !retryable(error) || due > run.deadline {
            return false;
        }
        run.due = Some(due);
        self.run = Some(run);
        true
    }
}

/// Whether a later fresh entry can succeed without the player doing anything.
const fn retryable(error: &GameplayEntryError) -> bool {
    match error {
        // The Platform or its directory does not answer.
        GameplayEntryError::DirectoryUnavailable
        | GameplayEntryError::DirectoryRequestFailed
        // A restarting World or Channel can be missing from the directory.
        | GameplayEntryError::TopologyUnavailable
        // The network, Gateway or game server is not ready.
        | GameplayEntryError::Rejected(PublicClass::TemporarilyUnavailable)
        | GameplayEntryError::ChannelFull
        // The server still holds the lost session.
        | GameplayEntryError::Rejected(
            PublicClass::SessionUnavailable | PublicClass::CharacterAlreadyActive,
        )
        | GameplayEntryError::AccountCharacterConflict => true,
        // The player has to sign in, also when the device is no longer remembered.
        GameplayEntryError::Rejected(
            PublicClass::AuthenticationRequired | PublicClass::RetryLogin,
        )
        | GameplayEntryError::Rejected(PublicClass::ClientUpdateRequired)
        | GameplayEntryError::ClientUpdateRequired { .. }
        | GameplayEntryError::Maintenance { .. }
        | GameplayEntryError::PremiumRequired { .. }
        // The character or World is gone.
        | GameplayEntryError::PreselectedCharacterUnavailable
        | GameplayEntryError::CharacterWorldMismatch
        | GameplayEntryError::WorldUnavailable
        | GameplayEntryError::TopologySelectionRequired
        | GameplayEntryError::DirectoryEmpty
        // The other side or the configuration refuses this client.
        | GameplayEntryError::DirectoryDisabled
        | GameplayEntryError::DirectoryInvalid
        | GameplayEntryError::NativeProtocolUnavailable
        | GameplayEntryError::InvalidConfiguration => false,
    }
}

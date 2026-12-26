//! Core part of `gameplay_transport::last_position`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod listed;

use crate::domain::CharacterRevision;
use crate::durability::channel_batch::SaveSession;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::character_last_position::LastPositionCell;
use crate::durability::character_last_position::LastPositionRecord;
use crate::durability::character_last_position::LastVitals;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::map::boot::BundleCollisionIndexExt;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

/// The most sessions a Channel tracks at once: the 500 player slots its carrier reserves for
/// player admission (`SPAWN_ACTIVATION_PLAYER_HEADROOM`, the D128 target of 500 concurrent
/// players per Channel). Not the listener's connection limit: a track outlives its socket while
/// the actor is held for reconnect, and a freed connection admits another character.
pub const MAX_TRACKED_SESSIONS: usize = 500;

/// `CHARPOS0-RL-01`: the interval between periodic last-position writes of one live Character
/// while its position has changed. The registry bounds it to 60..=300 seconds.
pub const LAST_POSITION_WRITE_INTERVAL: Duration = Duration::from_secs(300);

/// The part of the interval left for a write pass itself, after the deadline it woke for: its
/// captures and its batches of fence reads and writes ([`MAX_WRITE_LAG`]).
pub const WRITE_PASS_SLACK: Duration = Duration::from_secs(60);

/// The delay from a session's last durable (or unchanged) capture to its next deadline.
pub const NEXT_DUE: Duration = LAST_POSITION_WRITE_INTERVAL.saturating_sub(WRITE_PASS_SLACK);

/// The tracked sessions and the write-sequence generator. Never held across an await.
#[derive(Debug, Default)]
pub struct LastPositions {
    pub tracks: std::sync::Mutex<HashMap<GameSessionId, Track>>,
    pub sequence: AtomicU64,
}

#[derive(Debug, Clone, Copy)]
pub struct Track {
    pub actor: ExactActorRef,
    /// The Character revision of the admission fence. A periodic write fills the fence's
    /// `expected_character_revision` with it; the write does not read it (no root lock).
    pub revision: CharacterRevision,
    /// The cell and vitals last written or read for this Character; `None` when nothing is
    /// stored.
    pub written: Option<Saved>,
    pub written_at: Instant,
    pub trial_refill: Option<BuildOccurrence>,
    /// When the cell and vitals the stored row holds (or unchanged ones) were last captured.
    pub checked: Instant,
    /// The session as the list of the Channel names it, once a fence told its lease.
    pub listed: Option<SaveSession>,
    /// The list knows that this session has no condition and no cooldown.
    pub bare: bool,
}

impl Track {
    pub fn due(&self) -> Instant {
        self.checked + NEXT_DUE
    }
}

/// What a stored row holds that a periodic write compares with a capture: the cell and the
/// vitals (CHAR-VITALS-1). The digests are of the pinned content and do not change in a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saved {
    pub cell: LastPositionCell,
    pub vitals: Option<LastVitals>,
    pub rest: Option<[u32; 4]>,
}

impl Saved {
    pub const fn of(record: &LastPositionRecord) -> Self {
        Self {
            cell: record.cell,
            vitals: record.vitals,
            rest: record.rest,
        }
    }
}

impl LastPositions {
    /// The next write sequence: strictly greater than every earlier one of this process and
    /// never below the wall clock in microseconds, so a later process of the same lease (none
    /// exists today) still orders after this one.
    pub fn next_sequence(&self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_micros()).ok())
            .unwrap_or(0);
        let mut previous = self.sequence.load(Ordering::Relaxed);
        loop {
            let next = previous.saturating_add(1).max(now).max(1);
            match self.sequence.compare_exchange_weak(
                previous,
                next,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return next,
                Err(current) => previous = current,
            }
        }
    }

    pub fn track(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        written: Option<Saved>,
        revision: CharacterRevision,
    ) {
        if let Ok(mut tracks) = self.tracks.lock() {
            let now = Instant::now();
            tracks.insert(
                session,
                Track {
                    actor,
                    revision,
                    written,
                    written_at: now,
                    trial_refill: None,
                    checked: now,
                    listed: None,
                    bare: false,
                },
            );
        }
    }

    /// Native scope handoff remaps the same tracked actor without a second timer/sequence owner.
    pub fn transferred(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
        actor: ExactActorRef,
        record: &LastPositionRecord,
    ) -> bool {
        if let Ok(mut tracks) = self.tracks.lock()
            && let Some(mut track) = tracks
                .get(&source)
                .copied()
                .filter(|track| track.actor == actor)
        {
            tracks.remove(&source);
            track.written = Some(Saved::of(record));
            track.checked = Instant::now();
            track.written_at = track.checked;
            (track.listed, track.bare) = (None, false);
            tracks.insert(destination, track);
            return true;
        }
        false
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut tracks) = self.tracks.lock() {
            tracks.remove(&session);
        }
    }

    pub fn tracked(&self, session: GameSessionId) -> Option<Track> {
        self.tracks.lock().ok()?.get(&session).copied()
    }

    /// OPS-SAVE-1: every tracked session with its actor, for the shutdown flush of actor state.
    pub fn tracked_actors(&self) -> Vec<(GameSessionId, ExactActorRef)> {
        self.tracks
            .lock()
            .map(|tracks| {
                tracks
                    .iter()
                    .map(|(session, track)| (*session, track.actor))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The sessions due at `now`, or every tracked session when `all`, the most overdue first.
    pub fn due(&self, now: Instant, all: bool) -> Vec<(GameSessionId, Track)> {
        let mut due: Vec<_> = self
            .tracks
            .lock()
            .map(|tracks| {
                tracks
                    .iter()
                    .filter(|(_, track)| all || track.due() <= now)
                    .map(|(session, track)| (*session, *track))
                    .collect()
            })
            .unwrap_or_default();
        due.sort_by_key(|(_, track)| track.checked);
        due
    }

    /// The earliest deadline of any tracked session.
    pub fn next_due(&self) -> Option<Instant> {
        self.tracks.lock().ok()?.values().map(Track::due).min()
    }

    /// A capture at `at` of `actor` is durable (`saved`) or unchanged (`None`): its next deadline
    /// is measured from `at`. A track replaced by another actor in the meantime is left alone.
    pub fn settled(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        saved: Option<Saved>,
        at: Instant,
    ) {
        if let Ok(mut tracks) = self.tracks.lock()
            && let Some(track) = tracks.get_mut(&session)
            && track.actor == actor
        {
            if saved.is_some() && track.written_at <= at {
                track.written = saved;
                track.written_at = at;
            }
            track.checked = track.checked.max(at);
        }
    }

    /// DEATH-2: the in-session placement of `session`'s respawn consumed it and wrote (or an
    /// earlier attempt of it wrote) its respawn `cell`, with no vitals (the maxima).
    pub fn respawned(&self, session: GameSessionId, cell: LastPositionCell) {
        if let Ok(mut tracks) = self.tracks.lock()
            && let Some(track) = tracks.get_mut(&session)
        {
            track.written = Some(Saved {
                cell,
                vitals: None,
                rest: None,
            });
            track.checked = Instant::now();
            track.written_at = track.checked;
            track.trial_refill = None;
        }
    }
}

impl LastPositions {
    pub fn transfer_activity(
        &self,
        destination: &Self,
        old: GameSessionId,
        new: GameSessionId,
        actor: ExactActorRef,
    ) -> Result<bool, ()> {
        let mut source = self.tracks.lock().map_err(|_| ())?;
        let mut target = destination.tracks.lock().map_err(|_| ())?;
        if let Some(track) = target.get(&new) {
            return if track.actor == actor && !source.contains_key(&old) {
                Ok(true)
            } else {
                Err(())
            };
        }
        target.try_reserve(1).map_err(|_| ())?;
        if let Some(mut track) = source.remove(&old) {
            track.actor = actor;
            // The durable handoff wrote its own placement. First periodic pass must
            // compare the new actual scope; the source's cell is never assumed current.
            track.written = None;
            track.checked = Instant::now();
            track.written_at = track.checked;
            (track.listed, track.bare) = (None, false);
            target.insert(new, track);
            return Ok(true);
        }
        Ok(false)
    }
}

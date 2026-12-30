//! Core part of `gameplay_transport::last_position`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod listed;

use super::operator_event;
use crate::domain::CharacterRevision;
use crate::durability::bed_regen::BedPremiumGate;
use crate::durability::channel_batch::SaveSession;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::character_death::ConsumedRespawn;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::character_last_position::HouseLastPosition;
use crate::durability::character_last_position::LastPositionCell;
use crate::durability::character_last_position::LastPositionRecord;
use crate::durability::character_last_position::LastVitals;
use crate::durability::character_last_position::StoredLastPosition;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::login_position::LoginPosition;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::WorldId;
use crate::gameplay_transport::AdmissionOwners;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

pub use oteryn_gameplay_housing::last_position::house_cell as house_cell_rule;

/// The most sessions a Channel tracks at once: the 500 player slots its carrier reserves for
/// player admission (`SPAWN_ACTIVATION_PLAYER_HEADROOM`, the D128 target of 500 concurrent
/// players per Channel). Not the listener's connection limit: a track outlives its socket while
/// the actor is held for reconnect, and a freed connection admits another character.
pub const MAX_TRACKED_SESSIONS: usize = 500;

/// `CHARPOS0-RL-01`: the interval between periodic last-position writes of one live Character
/// while its position has changed. The registry bounds it to 60..=300 seconds.
pub const LAST_POSITION_WRITE_INTERVAL: Duration = Duration::from_secs(300);

/// The part of the interval left for a write pass itself, after the deadline it woke for: its
/// captures and its batches of fence reads and writes (`MAX_WRITE_LAG`).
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
    /// When a look that could not take the place last saw the actor where the row has it. A move
    /// that is not saved happened after this.
    pub stood_at: Instant,
    /// The outcome of a write is unknown, so the row may hold another place than `written`.
    pub unsure: bool,
}

impl Track {
    /// The stored row is known to hold `saved`.
    pub fn holds(&self, saved: Saved) -> bool {
        !self.unsure && self.written == Some(saved)
    }

    /// Every movement that is not saved yet happened after this.
    pub fn unsaved_since(&self) -> Instant {
        self.checked.max(self.stood_at)
    }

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
                    stood_at: now,
                    unsure: false,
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
            track.unsure = false;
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
                track.unsure = false;
            }
            track.checked = track.checked.max(at);
        }
    }

    /// `actor` stands where the row has it, and another flow holds its place back.
    pub fn stood(&self, session: GameSessionId, actor: ExactActorRef) {
        if let Ok(mut tracks) = self.tracks.lock()
            && let Some(track) = tracks.get_mut(&session)
            && track.actor == actor
        {
            track.stood_at = Instant::now();
        }
    }

    /// A write of `actor`'s place failed, or its answer was lost: nothing is left out as unchanged
    /// until one is stored.
    pub fn unsettled(&self, session: GameSessionId, actor: ExactActorRef) {
        if let Ok(mut tracks) = self.tracks.lock()
            && let Some(track) = tracks.get_mut(&session)
            && track.actor == actor
        {
            track.unsure = false;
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
            track.unsure = false;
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

pub const fn cell_of(position: MovementLocalPosition) -> LastPositionCell {
    LastPositionCell {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn transfer_activity_position(
        &self,
        destination: &Self,
        old: GameSessionId,
        new: GameSessionId,
        actor: ExactActorRef,
        character: crate::domain::CharacterId,
    ) -> Result<(), ()> {
        if !self.states.last_positions.transfer_activity(
            &destination.states.last_positions,
            old,
            new,
            actor,
        )? {
            // A concurrent source pass may already have forgotten a moved actor.
            // The handoff has committed the new placement before this fallback runs.
            let revision = destination
                .root
                .read_current_character(destination.character, character)
                .await
                .map_err(|_| ())?
                .revision;
            destination
                .states
                .last_positions
                .track(new, actor, None, revision);
        }
        Ok(())
    }
}

/// §3.3: what the durable rows decide for a new runtime actor, read under its session fence
/// before the first-entry Channel-owner step (`ComposedFreshAdmission::read_admission_position`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionPosition {
    /// Step 1: a pending respawn. The first-entry step places the actor at its cell; the
    /// respawn is consumed after the progression step.
    Respawn(ConsumedRespawn),
    Arrival(
        crate::durability::npc_travel::PendingArrival,
        Option<LastVitals>,
        Option<[u32; 4]>,
    ),
    /// Step 3: the stored last position, placed only if it is valid (else step 4).
    Stored(StoredLastPosition),
    /// No row: a first login, step 4.
    FirstLogin,
    /// P20: a stored row or a first login moved to this temple cell because the account's
    /// Premium ended in the premium area; the row's vitals and rest of this World still apply.
    /// The actual placed cell is persisted with citizenship before admission completes.
    Relocated(MovementLocalPosition, Option<LastVitals>, Option<[u32; 4]>),
}

impl AdmissionPosition {
    /// P20 overrides pending premium-area respawns and arrivals too; their obligations are
    /// consumed with the actual placement and citizenship after the first-entry owner step.
    pub fn relocated(&self, cell: MovementLocalPosition, world_id: WorldId) -> Self {
        match self {
            Self::Stored(row) if row.record.world_id == world_id => {
                Self::Relocated(cell, row.record.vitals, row.record.rest)
            }
            Self::Stored(_) | Self::FirstLogin | Self::Respawn(_) => {
                Self::Relocated(cell, None, None)
            }
            Self::Arrival(_, vitals, rest) | Self::Relocated(_, vitals, rest) => {
                Self::Relocated(cell, *vitals, *rest)
            }
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// A committed native scope transfer keeps the same LastPosition sequence/cadence owner.
    pub async fn track_transferred_position(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
        actor: ExactActorRef,
        record: &LastPositionRecord,
        character: crate::domain::CharacterId,
    ) -> Option<()> {
        if self
            .states
            .last_positions
            .transferred(source, destination, actor, record)
        {
            return Some(());
        }
        let revision = super::AdmissionRetryBudget::for_root(&destination, self.root)
            .retry_command_guard(async || {
                match self
                    .root
                    .read_current_character(self.character, character)
                    .await
                {
                    Err(
                        crate::durability::character_authority::CharacterAuthorityError::Unavailable(
                            error,
                        ),
                    ) => Err(error),
                    current => Ok(current),
                }
            })
            .await
            .ok()?
            .ok()?
            .revision;
        self.states
            .last_positions
            .track(destination, actor, Some(Saved::of(record)), revision);
        Some(())
    }

    pub fn invalidate_first_vocation_position(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        at: Instant,
    ) {
        if let Ok(mut tracks) = self.states.last_positions.tracks.lock()
            && let Some(track) = tracks.get_mut(&session)
            && track.actor == actor
            && track.written_at <= at
        {
            // The initial projection and the subsequent refill both bypass the periodic cache.
            track.written = None;
            track.written_at = at;
        }
    }

    pub fn set_trial_refill(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        occurrence: Option<BuildOccurrence>,
    ) {
        if let Ok(mut tracks) = self.states.last_positions.tracks.lock()
            && let Some(track) = tracks.get_mut(&session)
            && track.actor == actor
        {
            track.trial_refill = occurrence;
            track.written = None;
            track.written_at = Instant::now();
        }
    }

    /// The record of `cell` in the pinned context, with a fresh write sequence and no vitals (a
    /// placed respawn is at its maxima); taken under the runtime lock the caller holds.
    pub fn placed_record(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        cell: MovementLocalPosition,
    ) -> FinalLastPosition {
        let pin = runtime.content_pin();
        FinalLastPosition {
            record: LastPositionRecord {
                rest: None,
                world_id: self.world_id,
                cell: cell_of(cell),
                coordinate_frame_digest: pin.frame_binding_digest(),
                map_revision_digest: runtime.map_revision_digest(),
                server_artifact_digest: pin.server_artifact_digest(),
                vitals: None,
            },
            write_sequence: self.states.last_positions.next_sequence(),
        }
    }

    /// DEATH-2b with CHAR-POSITION-0 §3.3 step 1: the record the respawn consumption upserts for
    /// the placed cell; the session is tracked once the consumption settles.
    pub async fn respawn_last_position(&self, actor: ExactActorRef) -> Option<FinalLastPosition> {
        let runtime = self.runtime.lock().await;
        let snapshot = runtime.read_actor_position(actor).ok()?;
        Some(self.placed_record(&runtime, snapshot.position()))
    }

    /// Track `session` after its respawn consumption under `fence` wrote `placed`.
    pub fn track_respawned(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        placed: &FinalLastPosition,
        fence: CurrentCharacterGameplayFence,
    ) {
        self.states.last_positions.track(
            session,
            actor,
            Some(Saved::of(&placed.record)),
            fence.expected_character_revision,
        );
        self.states.last_positions.played_as(session, &fence);
    }

    /// The position facts of one login in one snapshot, after the bed regeneration is settled.
    pub async fn read_login_position(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<LoginPosition, ()> {
        if let Some(coordinator) = self.premium_coordinator {
            // First entry has not registered its session's Premium account yet.
            // Settle deployment delivery before borrowing the bed transaction's
            // holder; that transaction resolves the account under its own fence.
            coordinator
                .with_premium_batch_gate(&[], |_, _| Box::pin(async {}))
                .await
                .map_err(|_| ())?;
        }
        let premium: Option<&dyn BedPremiumGate> = self.premium_coordinator.map(|gate| gate as _);
        self.root
            .settle_bed_regen(self.character, self.holder, fence, premium)
            .await
            .map_err(|_| ())?;
        self.root
            .read_login_position(self.character, self.holder, fence)
            .await
            .map_err(|error| {
                operator_event(&format!("last_position_read_failed reason={error}"));
            })
    }

    /// §3.3 steps 3 and 4, once no pending respawn is left to consume: track `session` with the
    /// stored cell and vitals its first entry was decided by. `false` when that entry was decided
    /// by a pending respawn that is no longer pending: the admission is not playable, nothing is
    /// written and the session stays untracked, so it never overwrites the stored row.
    pub fn track_restored(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        decided: &AdmissionPosition,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        let written = match decided {
            AdmissionPosition::Stored(stored) => Some(Saved::of(&stored.record)),
            AdmissionPosition::FirstLogin | AdmissionPosition::Relocated(_, _, _) => None,
            AdmissionPosition::Respawn(_) | AdmissionPosition::Arrival(_, _, _) => {
                operator_event("admitted_respawn_no_longer_pending");
                return false;
            }
        };
        self.states.last_positions.track(
            session,
            actor,
            written,
            fence.expected_character_revision,
        );
        self.states.last_positions.played_as(session, &fence);
        true
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn has_training_to_flush(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> bool {
        // Exercise can take the runtime lock while holding its session owner.
        if self.has_exercise_run(session, actor).await {
            return true;
        }
        let runtime = self.runtime.lock().await;
        if runtime.player_control_facts(actor, session).is_ok() {
            // Proficiency progresses independently of spell training. Queued deaths may
            // still owe this contributor credit when shutdown takes its first snapshot.
            let pending = self.states.proficiencies.lock().map_or(true, |states| {
                states
                    .get(&session)
                    .is_some_and(|state| state.checkpoint_due(self.owner_now().get(), true))
            });
            if pending
                || !self
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .proficiency_principals(session)
                    .is_empty()
            {
                return true;
            }
        }
        self.states
            .spell_states
            .lock()
            .await
            .has_training_to_flush(&runtime, actor, session)
    }
}

/// One captured position: its record and the sequence it was captured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    pub record: LastPositionRecord,
    pub house: Option<HouseLastPosition>,
    pub write_sequence: u64,
    pub at: Instant,
    pub pending_vocation_refill: Option<BuildOccurrence>,
}

impl AdmissionOwners<'_, '_, '_> {
    /// One line for a session that ended while its last position kept an earlier state.
    pub fn report_missing_final_position(missing: Option<&'static str>) {
        if let Some(reason) = missing {
            operator_event(&format!("event=release_without_position reason={reason}"));
        }
    }
}

/// The first choice of the entry cell: the pending respawn, else the last position.
pub fn admission_position(read: &LoginPosition) -> AdmissionPosition {
    match (&read.respawn, &read.last) {
        (Some(pending), _) => AdmissionPosition::Respawn(pending.clone()),
        (None, Some(stored)) => AdmissionPosition::Stored(*stored),
        (None, None) => AdmissionPosition::FirstLogin,
    }
}

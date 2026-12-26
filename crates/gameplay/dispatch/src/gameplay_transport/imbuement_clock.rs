//! Server-owned eligible-time sampling. The spell lane serializes equipment moves,
//! checkpoints and release; no client command or capability advances these clocks.
use super::task_board::host::ClockCheckpointError;
use super::task_board::host::ComposedFreshAdmission;
use super::task_board::host::Part;
use super::task_board::host::Unsaved;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::imbuement::{
    EquippedImbuement, ImbuementCheckpoint, ImbuementCheckpointOutcome, ImbuementElapsed,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use sha2::{Digest, Sha256};

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use oteryn_gameplay_items::imbuement::{IMBUEMENT_CHECKPOINT_INTERVAL_MS, consumes_elapsed};

const CHECKPOINT_US: u64 = IMBUEMENT_CHECKPOINT_INTERVAL_MS * 1_000;
type ImbuementCheckpointFailure = (ClockCheckpointError, Option<Vec<EquippedImbuement>>);

#[derive(Debug, Clone, Copy)]
pub(super) enum FightSource {
    Pve,
    Pvp,
}

#[derive(Debug, Default)]
struct FightTime {
    at: u64,
    covered: u64,
    deadlines: [u64; 2],
    dead: bool,
}

impl FightTime {
    fn through(&self, now: u64) -> u64 {
        let end = self.deadlines[0].max(self.deadlines[1]).min(now);
        self.covered.saturating_add(end.saturating_sub(self.at))
    }

    fn transition(&mut self, now: u64, source: FightSource, until: u64) {
        // A delayed owner pass may supply an older action timestamp. Only extend
        // the still-unsettled window for such an action.
        let now = now.max(self.at);
        self.covered = self.through(now);
        self.at = now;
        self.deadlines[source as usize] = if self.dead { 0 } else { until };
    }
}

#[derive(Debug)]
struct Availability {
    occurrence: [u8; 16],
    utility: bool,
    /// Absolute cutoff on this occurrence's elapsed-time axis. None is suspended.
    until: Option<u64>,
}

impl Availability {
    fn active(&self, now: u64, fight: u64) -> bool {
        let elapsed = if self.utility { now } else { fight };
        self.until.is_some_and(|until| elapsed < until)
    }
}

#[derive(Debug, Default)]
struct LiveState {
    fight: FightTime,
    availability: Vec<Availability>,
}

#[derive(Debug, Default)]
pub(super) struct LiveImbuements(Mutex<LiveState>);

impl LiveImbuements {
    pub(super) fn transition(&self, now: u64, source: FightSource, until: u64) {
        self.state().fight.transition(now, source, until);
    }

    pub(super) fn set_alive(&self, now: u64, alive: bool) {
        let mut state = self.state();
        let fight = &mut state.fight;
        if !alive {
            fight.transition(now, FightSource::Pve, 0);
            fight.transition(now, FightSource::Pvp, 0);
        }
        fight.dead = !alive;
    }

    fn state(&self) -> MutexGuard<'_, LiveState> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn retain_available(&self, now: u64, worn: &mut Vec<EquippedImbuement>) {
        let state = self.state();
        let fight = state.fight.through(now);
        worn.retain(|row| {
            state
                .availability
                .iter()
                .any(|entry| entry.occurrence == row.occurrence && entry.active(now, fight))
        });
    }
}

struct WornOccurrence {
    row: EquippedImbuement,
    id: String,
    used_us: u64,
}

impl WornOccurrence {
    fn utility(&self) -> bool {
        consumes_elapsed(self.row.category, false)
    }

    fn available_us(&self) -> u64 {
        let remaining = u64::from(self.row.remaining_ms) * 1_000;
        remaining.min(CHECKPOINT_US).saturating_sub(self.used_us)
    }
    fn debit(&self) -> Option<ImbuementElapsed> {
        let before_ms = self.row.remaining_ms;
        let elapsed_ms = u32::try_from(self.used_us / 1_000).ok()?;
        (elapsed_ms != 0 || before_ms == 0).then(|| ImbuementElapsed {
            item: uuid(&self.row.item),
            occurrence: self.id.clone(),
            before_ms,
            after_ms: before_ms.saturating_sub(elapsed_ms),
        })
    }
}

pub(super) type ImbuementClocks = Arc<Mutex<HashMap<GameSessionId, ImbuementClock>>>;

/// Recheck the exact occurrence when a qualified equipment or capacity read
/// is used. Storage can wait while the live cutoff advances.
pub(super) struct ImbuementAvailability {
    clocks: ImbuementClocks,
    session: Option<GameSessionId>,
    now: Box<dyn Fn() -> u64 + Send + Sync>,
}

impl ImbuementAvailability {
    pub(super) fn is_suspended(&self, occurrence: &str) -> bool {
        let clocks = self
            .clocks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = (self.now)();
        if let Some(session) = self.session {
            return clocks
                .get(&session)
                .is_some_and(|clock| clock.is_suspended(now, occurrence));
        }
        clocks
            .values()
            .any(|clock| clock.is_suspended(now, occurrence))
    }
}

pub(super) struct ImbuementClock {
    pub(super) revision: u64,
    at_us: u64,
    fight_us: u64,
    worn: Vec<WornOccurrence>,
    worn_known: bool,
    current_worn_read: bool,
    pub(super) refresh_equipment: bool,
    pub(super) pending: Option<ImbuementCheckpoint>,
    write_failed: bool,
    serial: u64,
    pub(super) live: Arc<LiveImbuements>,
}

#[cfg(test)]
impl ImbuementClock {
    pub(super) fn fixture(at_ms: u64) -> Self {
        Self::new(at_ms.saturating_mul(1_000), 1)
    }

    pub(super) fn sampled_at_ms(&self) -> u64 {
        self.at_us / 1_000
    }

    /// Retain `request` as a checkpoint whose durable write failed at `now`.
    pub(super) fn retain_failed_request(&mut self, now: u64, request: ImbuementCheckpoint) {
        self.pending = Some(request);
        self.fail_write(now);
    }
}

fn uuid(bytes: &[u8; 16]) -> String {
    let h: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

impl ImbuementClock {
    pub(super) fn new(now: u64, revision: u64) -> Self {
        Self {
            revision,
            at_us: now,
            fight_us: 0,
            worn: Vec::new(),
            worn_known: false,
            current_worn_read: false,
            refresh_equipment: false,
            pending: None,
            write_failed: false,
            serial: 0,
            live: Arc::default(),
        }
    }

    fn suspended_request(&self) -> Option<&ImbuementCheckpoint> {
        self.pending.as_ref().filter(|_| self.write_failed)
    }

    fn suspended_request_occurrences(&self) -> impl Iterator<Item = &str> {
        self.suspended_request()
            .into_iter()
            .flat_map(|pending| &pending.changes)
            .map(|change| change.occurrence.as_str())
    }

    fn is_suspended(&self, now: u64, occurrence: &str) -> bool {
        if self
            .suspended_request_occurrences()
            .any(|id| id == occurrence)
        {
            return true;
        }
        let Some(worn) = self.worn.iter().find(|entry| entry.id == occurrence) else {
            return false;
        };
        let state = self.live.state();
        state.availability.iter().any(|entry| {
            entry.occurrence == worn.row.occurrence && !entry.active(now, state.fight.through(now))
        })
    }

    pub(super) fn retain_available_imbuements(&self, now: u64, worn: &mut Vec<EquippedImbuement>) {
        // This read may include a newly equipped lifetime the clock has yet to observe.
        let state = self.live.state();
        let fight = state.fight.through(now);
        worn.retain(|row| {
            if let Some(entry) = state
                .availability
                .iter()
                .find(|entry| entry.occurrence == row.occurrence)
            {
                return entry.active(now, fight);
            }
            let occurrence = uuid(&row.occurrence);
            !self
                .suspended_request_occurrences()
                .any(|id| id == occurrence)
        });
    }

    fn worn_snapshot(&self) -> Vec<EquippedImbuement> {
        self.worn.iter().map(|entry| entry.row.clone()).collect()
    }

    fn fallback_worn(&self) -> Option<Vec<EquippedImbuement>> {
        self.worn_known.then(|| self.worn_snapshot())
    }

    fn finish_refresh(
        refreshed: Result<(), ClockCheckpointError>,
        clock: Option<&Self>,
    ) -> Result<(), ImbuementCheckpointFailure> {
        refreshed.map_err(|error| (error, clock.and_then(Self::fallback_worn)))
    }

    fn publish_availability(&self) {
        let availability = self
            .worn
            .iter()
            .map(|entry| {
                let utility = entry.utility();
                let elapsed = if utility { self.at_us } else { self.fight_us };
                let pending = self
                    .suspended_request_occurrences()
                    .any(|id| id == entry.id);
                Availability {
                    occurrence: entry.row.occurrence,
                    utility,
                    until: (!pending).then(|| elapsed.saturating_add(entry.available_us())),
                }
            })
            .collect();
        self.live.state().availability = availability;
    }

    fn settle(&mut self, now: u64) {
        let now = now.max(self.at_us);
        let fight = self.live.state().fight.through(now).max(self.fight_us);
        let wall_delta = now - self.at_us;
        let fight_delta = fight.saturating_sub(self.fight_us);
        let pending = self.pending.as_ref().filter(|_| self.write_failed);
        for entry in &mut self.worn {
            if pending.is_some_and(|pending| {
                pending
                    .changes
                    .iter()
                    .any(|change| change.occurrence == entry.id)
            }) {
                continue;
            }
            let elapsed = if entry.utility() {
                wall_delta
            } else {
                fight_delta
            };
            entry.used_us += elapsed.min(entry.available_us());
        }
        self.at_us = now;
        self.fight_us = fight;
    }

    pub(super) fn observe(&mut self, now: u64, observed: Option<Vec<EquippedImbuement>>) {
        self.settle(now);
        self.current_worn_read = observed.is_some();
        let Some(observed) = observed else {
            return;
        };
        self.worn_known = true;
        // A budget-only checkpoint updates the shared gate. Equipment only needs a
        // fresh projection when its contributing occurrences change.
        self.refresh_equipment |= self
            .worn
            .iter()
            .map(|entry| &entry.row)
            .filter(|row| row.category != 8)
            .map(|row| (row.item, row.occurrence, row.category, row.tier))
            .ne(observed
                .iter()
                .filter(|row| row.category != 8)
                .map(|row| (row.item, row.occurrence, row.category, row.tier)));
        let pending = self.pending.as_ref();
        self.worn = observed
            .into_iter()
            .map(|row| {
                let previous = self.worn.iter().find(|entry| {
                    entry.row.item == row.item && entry.row.occurrence == row.occurrence
                });
                if let Some(previous) = previous {
                    // A read may already see this unresolved commit. Its receipt still
                    // owns the change to the confirmed remainder and the captured debt.
                    let unresolved = pending.is_some_and(|pending| {
                        pending
                            .changes
                            .iter()
                            .any(|change| change.occurrence == previous.id)
                    });
                    let mut row = row;
                    if unresolved {
                        row.remaining_ms = previous.row.remaining_ms;
                    }
                    WornOccurrence {
                        row,
                        id: previous.id.clone(),
                        used_us: previous.used_us,
                    }
                } else {
                    let id = uuid(&row.occurrence);
                    WornOccurrence {
                        row,
                        id,
                        used_us: 0,
                    }
                }
            })
            .collect();
        self.publish_availability();
    }

    fn fail_write(&mut self, now: u64) {
        self.settle(now);
        self.write_failed = true;
        self.publish_availability();
    }

    fn confirm(&mut self, now: u64, request: &ImbuementCheckpoint) {
        // Settle through acknowledgement with the old suspension still in force.
        // This also preserves time accrued by occurrences outside the request.
        self.settle(now);
        self.worn.retain_mut(|entry| {
            let Some(change) = request
                .changes
                .iter()
                .find(|change| change.occurrence == entry.id)
            else {
                return true;
            };
            if change.after_ms == 0 && entry.row.category != 8 {
                self.refresh_equipment = true;
            }
            entry.row.remaining_ms = change.after_ms;
            entry.used_us = entry
                .used_us
                .saturating_sub(u64::from(change.before_ms - change.after_ms) * 1_000);
            change.after_ms > 0
        });
        self.pending = None;
        self.write_failed = false;
        self.publish_availability();
    }

    fn discard_stale_receipt(&mut self, now: u64, worn: Vec<EquippedImbuement>) {
        // The fenced write proved the receipt absent and its inputs stale.
        // Keep unpaid use for surviving occurrences, including ones in the batch.
        self.settle(now);
        self.pending = None;
        self.write_failed = false;
        self.observe(now, Some(worn));
    }

    fn move_debits(&mut self, now: u64, removed: &[[u8; 16]]) -> Vec<ImbuementElapsed> {
        self.settle(now);
        self.worn
            .iter()
            .filter(|entry| removed.contains(&entry.row.item))
            .filter_map(WornOccurrence::debit)
            .collect()
    }

    fn retire_moved_worn(&mut self, removed: &[[u8; 16]]) {
        self.worn.retain(|entry| {
            let retained = !removed.contains(&entry.row.item);
            self.refresh_equipment |= !retained && entry.row.category != 8;
            retained
        });
        self.current_worn_read = false;
        self.publish_availability();
    }

    fn stage_checkpoint(
        &mut self,
        session: GameSessionId,
        registration_revision: u64,
        connection_generation: u64,
        now: u64,
    ) -> Result<Option<ImbuementCheckpoint>, ()> {
        if self.pending.is_some() {
            // The previous attempt did not confirm, including a cancelled await.
            self.fail_write(now);
            return Ok(self.pending.clone());
        }
        // A retained projection can accrue debt, but only a successful worn
        // read can stage a new durable request.
        if !self.current_worn_read {
            return Ok(None);
        }
        let changes = self
            .worn
            .iter()
            .filter_map(WornOccurrence::debit)
            .collect::<Vec<_>>();
        if changes.is_empty() {
            return Ok(None);
        }
        self.serial = self.serial.checked_add(1).ok_or(())?;
        let digest: [u8; 32] = Sha256::new()
            .chain_update(b"oteryn:imbuement-checkpoint:v2")
            .chain_update(session.as_bytes())
            .chain_update(registration_revision.to_be_bytes())
            .chain_update(connection_generation.to_be_bytes())
            .chain_update(now.to_be_bytes())
            .chain_update(self.serial.to_be_bytes())
            .finalize()
            .into();
        let mut transaction_id = [0; 16];
        transaction_id.copy_from_slice(&digest[..16]);
        transaction_id[6] = (transaction_id[6] & 15) | 0x70;
        transaction_id[8] = (transaction_id[8] & 63) | 0x80;
        self.pending = Some(ImbuementCheckpoint {
            transaction_id,
            changes,
        });
        self.publish_availability();
        Ok(self.pending.clone())
    }
}

#[cfg(test)]
#[test]
fn failed_checkpoint_suspends_only_pending_imbuement_occurrences() {
    let featherweight = EquippedImbuement {
        item: [1; 16],
        slot: 0,
        category: 8,
        tier: 1,
        remaining_ms: 5_000,
        occurrence: [2; 16],
    };
    let slash = EquippedImbuement {
        item: [3; 16],
        category: 19,
        occurrence: [4; 16],
        ..featherweight.clone()
    };
    let pending = ImbuementCheckpoint {
        transaction_id: [5; 16],
        changes: vec![ImbuementElapsed {
            item: uuid(&featherweight.item),
            occurrence: uuid(&featherweight.occurrence),
            before_ms: 5_000,
            after_ms: 3_000,
        }],
    };
    let mut clock = ImbuementClock::new(0, 0);
    clock.observe(0, Some(vec![featherweight.clone(), slash.clone()]));
    clock.pending = Some(pending);
    clock.fail_write(0);
    let mut worn = clock.worn_snapshot();
    clock.retain_available_imbuements(0, &mut worn);
    assert_eq!(worn.as_slice(), std::slice::from_ref(&slash));

    let replacement = EquippedImbuement {
        occurrence: [6; 16],
        ..featherweight
    };
    let mut worn = vec![replacement.clone()];
    clock.retain_available_imbuements(0, &mut worn);
    assert_eq!(worn, [replacement]);

    let mut worn = vec![slash];
    clock.live.transition(0, FightSource::Pve, 60_000_000);
    clock.settle(5_000_000);
    clock.retain_available_imbuements(5_000_000, &mut worn);
    assert!(
        worn.is_empty(),
        "effects stop at zero even during another receipt's replay"
    );
}

#[cfg(test)]
#[test]
fn monster_hit_after_read_timeouts_charges_only_fight_overlap() {
    let (mut clock, _) = pending_featherweight_and_snake_skin();
    clock.observe(89_000_000, None); // Worn read timed out.
    clock
        .live
        .transition(90_000_000, FightSource::Pve, 140_000_000);
    clock.settle(90_100_000);
    assert_eq!(clock.worn[1].used_us, 100_000);
    // A PvP window overlaps the PvE window and extends the union.
    clock
        .live
        .transition(120_000_000, FightSource::Pvp, 150_000_000);
    clock.settle(151_000_000);
    assert_eq!(clock.worn[1].used_us, 60_000_000);
}

#[cfg(test)]
#[test]
fn unconfirmed_imbuement_debt_stops_effect_at_one_interval() -> Result<(), ()> {
    let (mut clock, mut worn) = pending_featherweight_and_snake_skin();
    clock.live.transition(0, FightSource::Pve, 60_000_000);
    clock
        .live
        .transition(45_000_000, FightSource::Pve, 105_000_000);
    // Even when the periodic pass is late, the effect read enforces its cutoff.
    clock.live.retain_available(90_000_000, &mut worn);
    assert!(
        worn.is_empty(),
        "unconfirmed Snake Skin must stop at 60 seconds"
    );
    clock.settle(90_000_000);
    let featherweight = clock.pending.clone().ok_or(())?;
    clock.confirm(90_000_000, &featherweight);
    let session = session_for_clock_test().map_err(|_| ())?;
    let confirming = clock
        .stage_checkpoint(session, 1, 1, 90_000_000)?
        .ok_or(())?;
    assert_eq!(confirming.changes[0].after_ms, 60_000);
    // The next periodic pass retries the suspended occurrence without a command.
    clock.fail_write(90_000_000);
    clock.settle(91_000_000);
    let retry = clock
        .stage_checkpoint(session, 1, 1, 91_000_000)?
        .ok_or(())?;
    assert_eq!(retry.transaction_id, confirming.transaction_id);
    assert_eq!(retry.changes[0].after_ms, confirming.changes[0].after_ms);
    clock.confirm(91_000_000, &retry);
    let mut restored = clock.worn_snapshot();
    clock.live.retain_available(91_000_000, &mut restored);
    assert!(restored.iter().any(|row| row.occurrence == [4; 16]));
    Ok(())
}

#[cfg(test)]
#[test]
fn committed_imbuement_expiry_removes_protection_when_refresh_times_out() -> Result<(), ()> {
    let (mut clock, _) = pending_featherweight_and_snake_skin();
    let mut worn = clock.worn_snapshot();
    worn[1].remaining_ms = 500;
    clock.observe(0, Some(worn.clone()));
    clock.live.transition(0, FightSource::Pve, 60_000_000);
    clock.settle(500_000);
    let session = session_for_clock_test().map_err(|_| ())?;
    let featherweight = clock.pending.clone().ok_or(())?;
    clock.confirm(500_000, &featherweight);
    let expiry = clock.stage_checkpoint(session, 1, 1, 500_000)?.ok_or(())?;
    assert_eq!(expiry.changes[0].after_ms, 0);
    clock.confirm(500_000, &expiry);
    let Err((_, Some(fallback))) = ImbuementClock::finish_refresh(
        Err(ClockCheckpointError::rejected("test refresh")),
        Some(&clock),
    ) else {
        return Err(());
    };
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].occurrence, [2; 16]);
    clock.live.retain_available(500_000, &mut worn);
    assert_eq!(
        worn.len(),
        1,
        "the old live projection loses the deleted occurrence"
    );
    assert_eq!(worn[0].occurrence, [2; 16]);
    Ok(())
}

#[cfg(test)]
fn pending_featherweight_and_snake_skin() -> (ImbuementClock, Vec<EquippedImbuement>) {
    let worn = vec![
        EquippedImbuement {
            item: [1; 16],
            slot: 0,
            category: 8,
            tier: 1,
            remaining_ms: 120_000,
            occurrence: [2; 16],
        },
        EquippedImbuement {
            item: [3; 16],
            slot: 0,
            category: 3,
            tier: 1,
            remaining_ms: 120_000,
            occurrence: [4; 16],
        },
    ];
    let mut clock = ImbuementClock::new(0, 0);
    clock.observe(0, Some(worn.clone()));
    clock.pending = Some(ImbuementCheckpoint {
        transaction_id: [5; 16],
        changes: vec![ImbuementElapsed {
            item: uuid(&[1; 16]),
            occurrence: uuid(&[2; 16]),
            before_ms: 120_000,
            after_ms: 119_000,
        }],
    });
    clock.serial = 1;
    clock.fail_write(0);
    (clock, worn)
}

#[cfg(test)]
fn session_for_clock_test() -> Result<GameSessionId, &'static str> {
    let mut id = [8; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    GameSessionId::decode(&id).map_err(|_| "clock test session")
}

#[cfg(test)]
#[test]
fn pending_featherweight_replay_charges_snake_skin_combat_once() -> Result<(), &'static str> {
    let (mut clock, worn) = pending_featherweight_and_snake_skin();
    let session = session_for_clock_test()?;
    clock.observe(10_000_000, Some(worn.clone()));
    clock
        .live
        .transition(10_000_000, FightSource::Pve, 70_000_000);
    clock.observe(10_200_000, Some(worn.clone()));
    let featherweight = clock
        .stage_checkpoint(session, 1, 1, 10_200_000)
        .map_err(|_| "replay transaction")?
        .ok_or("replay batch")?;
    clock.observe(10_400_000, Some(worn));
    clock.confirm(10_400_000, &featherweight);
    let combat = clock
        .stage_checkpoint(session, 1, 1, 10_400_000)
        .map_err(|_| "combat transaction")?
        .ok_or("combat batch")?;
    assert_eq!(combat.changes.len(), 1);
    assert_eq!(combat.changes[0].occurrence, uuid(&[4; 16]));
    assert_eq!(combat.changes[0].after_ms, 119_600);
    clock.confirm(10_400_000, &combat);
    assert!(
        clock
            .stage_checkpoint(session, 1, 1, 10_400_000)
            .map_err(|_| "checkpoint")?
            .is_none()
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn worn_read_timeout_keeps_last_known_imbuements() {
    let mut unknown = ImbuementClock::new(0, 0);
    unknown.observe(1_000, None);
    assert!(
        unknown.fallback_worn().is_none(),
        "first read must establish worn state"
    );

    let (mut clock, _) = pending_featherweight_and_snake_skin();
    let mut worn = clock.worn_snapshot();
    clock.observe(1_000, None);
    assert_eq!(clock.worn_snapshot(), worn);
    clock.live.retain_available(1_000, &mut worn);
    assert_eq!(worn.len(), 1);
    assert_eq!(worn[0].occurrence, [4; 16]);

    clock.observe(2_000, Some(Vec::new()));
    assert_eq!(clock.fallback_worn(), Some(Vec::new()));
}

#[cfg(test)]
#[test]
fn worn_read_outage_replays_only_the_existing_imbuement_receipt() -> Result<(), &'static str> {
    let (mut clock, worn) = pending_featherweight_and_snake_skin();
    let session = session_for_clock_test()?;
    clock.live.transition(0, FightSource::Pve, CHECKPOINT_US);
    clock.observe(200_000, None);
    let initial = clock.pending.clone().ok_or("original receipt")?;
    let retry = clock
        .stage_checkpoint(session, 1, 1, 200_000)
        .map_err(|()| "retry")?
        .ok_or("retry without a worn read")?;
    assert_eq!(retry.transaction_id, initial.transaction_id);
    clock.confirm(200_000, &retry);
    assert!(
        clock
            .stage_checkpoint(session, 1, 1, 200_000)
            .map_err(|()| "checkpoint")?
            .is_none(),
        "a stale worn snapshot cannot authorize fresh debt during an outage"
    );

    clock.observe(200_000, Some(vec![worn[1].clone()]));
    let next = clock
        .stage_checkpoint(session, 1, 1, 200_000)
        .map_err(|()| "checkpoint")?
        .ok_or("fresh custody authorizes the preserved combat debt")?;
    assert_eq!(next.changes.len(), 1);
    assert_eq!(next.changes[0].after_ms, 119_800);
    Ok(())
}

#[cfg(test)]
#[test]
fn capacity_entry_excludes_featherweight_that_expired_while_waiting() -> Result<(), &'static str> {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    let (mut clock, worn) = pending_featherweight_and_snake_skin();
    clock.pending = None;
    clock.write_failed = false;
    clock.observe(0, Some(worn));
    let time = Arc::new(AtomicU64::new(CHECKPOINT_US - 1));
    let session = session_for_clock_test()?;
    let clocks = Arc::new(Mutex::new(HashMap::from([(session, clock)])));
    let for_pickup = ImbuementAvailability {
        clocks: clocks.clone(),
        session: Some(session),
        now: Box::new({
            let time = time.clone();
            move || time.load(Relaxed)
        }),
    };
    let for_any_recipient = ImbuementAvailability {
        clocks,
        session: None,
        now: Box::new({
            let time = time.clone();
            move || time.load(Relaxed)
        }),
    };
    let occurrence = uuid(&[2; 16]);
    assert!(!for_pickup.is_suspended(&occurrence));
    assert!(!for_any_recipient.is_suspended(&occurrence));
    time.store(CHECKPOINT_US, Relaxed);
    assert!(
        for_pickup.is_suspended(&occurrence),
        "the fenced capacity read must see the cutoff reached while waiting"
    );
    assert!(for_any_recipient.is_suspended(&occurrence));
    assert!(!for_any_recipient.is_suspended(&uuid(&[6; 16])));
    Ok(())
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn imbuement_availability(
        &self,
        session: Option<GameSessionId>,
    ) -> ImbuementAvailability {
        let origin = self.clock_origin;
        #[cfg(test)]
        let test_time = self.states.test_owner_time.clone();
        ImbuementAvailability {
            clocks: self.states.timed_items.imbuement_clock_handle(),
            session,
            now: Box::new(move || {
                super::task_board::host::owner_time(
                    origin,
                    #[cfg(test)]
                    &test_time,
                )
                .get()
            }),
        }
    }

    pub(super) fn equipment_move_imbuement_debits(
        &self,
        session: GameSessionId,
        removed: &[[u8; 16]],
    ) -> Vec<ImbuementElapsed> {
        let mut clocks = self.states.timed_items.imbuement_clocks();
        clocks.get_mut(&session).map_or_else(Vec::new, |clock| {
            clock.move_debits(self.owner_now().get(), removed)
        })
    }

    pub(super) fn commit_moved_imbuements(&self, session: GameSessionId, removed: &[[u8; 16]]) {
        if removed.is_empty() {
            return;
        }
        let timed = &self.states.timed_items;
        if let Some(clock) = timed.imbuement_clocks().get_mut(&session) {
            clock.retire_moved_worn(removed);
            clock.revision = timed.next_imbuement_revision();
        }
    }

    /// Prove the staged read still belongs to the same actor, scope, lease and transport.
    pub(super) fn imbuement_fence_scope(
        states: &super::task_board::host::ChannelSpellStates,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Option<bool> {
        runtime.owner_fence().ok()?;
        let session = fence.game_session_id;
        let (scope, generation, lease, house) =
            if let Ok(state) = runtime.house_actor_state(actor, session) {
                (state.scope, state.generation, state.lease, true)
            } else {
                // Checkpointing also serves the physically retained reconnect-grace actor.
                let (held_session, lease) = runtime.present_player_lease(actor).ok()?;
                if held_session != session {
                    return None;
                }
                let binding = runtime.binding();
                (
                    binding.runtime_scope(),
                    binding.scope_generation(),
                    lease,
                    false,
                )
            };
        if scope != fence.runtime_scope
            || generation != fence.scope_ownership_generation
            || lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
        {
            return None;
        }
        states
            .current_cooldown_transport(actor, session, fence.connection_generation.get())
            .then_some(house)
    }

    #[cfg(test)]
    pub(super) async fn checkpoint_imbuement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        self.checkpoint_imbuement_equipment_with_snapshot(actor, session, fence)
            .await
            .is_ok()
    }

    /// Called under the spell lane. A write failure provides a fenced worn sample for
    /// fallback projection. Without a sample, the installed effects are kept.
    pub(super) async fn checkpoint_imbuement_equipment_with_snapshot(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), ImbuementCheckpointFailure> {
        'sample: loop {
            if fence.game_session_id != session {
                return Err((ClockCheckpointError::rejected("imbuement session"), None));
            }
            let item_fence = fence.item_fence();
            let timed = &self.states.timed_items;
            let (house, revision) = {
                let (runtime, states) = self.runtime_with_spell_states().await;
                let Some(house) = Self::imbuement_fence_scope(&states, &runtime, actor, item_fence)
                else {
                    return Err((ClockCheckpointError::rejected("imbuement fence"), None));
                };
                let revision = timed
                    .imbuement_clocks()
                    .get(&session)
                    .map(|clock| clock.revision);
                (house, revision)
            };
            let house_origin = house.then(|| *self.channel_id.as_bytes());
            let read_worn = async {
                match house_origin {
                    Some(origin) => {
                        self.root
                            .read_house_worn_imbuements(self.character, self.holder, fence, origin)
                            .await
                    }
                    None => {
                        self.root
                            .read_worn_imbuements(self.character, self.holder, fence)
                            .await
                    }
                }
            };
            #[cfg(test)]
            let observed = if FAIL_NEXT_WORN_IMBUEMENT_READ
                .try_with(|fail| fail.replace(false))
                .unwrap_or(false)
            {
                Err(crate::durability::DurabilityError::Unavailable)
            } else {
                read_worn.await
            };
            #[cfg(not(test))]
            let observed = read_worn.await;
            let (worn, read_error) = match observed {
                Ok(worn) => (Some(worn), None),
                Err(error) => (None, Some(error)),
            };
            let stage = |clock: &mut ImbuementClock| {
                clock
                    .stage_checkpoint(
                        session,
                        self.holder.fact().registration_revision(),
                        fence.connection_generation.get(),
                        self.owner_now().get(),
                    )
                    .map_err(|()| (ClockCheckpointError::rejected("imbuement debit"), None))
            };
            let (mut pending, mut revision) = {
                let (runtime, states) = self.runtime_with_spell_states().await;
                if Self::imbuement_fence_scope(&states, &runtime, actor, item_fence) != Some(house)
                {
                    return Err((
                        ClockCheckpointError::rejected("imbuement sample fence"),
                        None,
                    ));
                }
                let mut clocks = timed.imbuement_clocks();
                if clocks.get(&session).map(|clock| clock.revision) != revision {
                    continue;
                }
                let now = self.owner_now().get();
                let revision = timed.next_imbuement_revision();
                let clock = clocks
                    .entry(session)
                    .or_insert_with(|| ImbuementClock::new(now, revision));
                clock.observe(now, worn);
                clock.revision = revision;
                (stage(clock)?, revision)
            };
            // At most the original batch and one batch of independently accrued use.
            // Further use during either write belongs to the next owner pass.
            let mut attempts = 0;
            while let Some(request) = pending {
                // Imbued items are worn, and no action in memory touches an imbued item.
                let writing = self
                    .states
                    .server_item_write(session, Part::Worn, Unsaved::Overtake);
                let write = self
                    .root
                    .checkpoint_imbuements_in_scope(
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        house_origin,
                    )
                    .await;
                let (runtime, states) = self.runtime_with_spell_states().await;
                if Self::imbuement_fence_scope(&states, &runtime, actor, item_fence) != Some(house)
                {
                    return match write {
                        Ok(_) => Err((
                            ClockCheckpointError::rejected("imbuement write fence"),
                            None,
                        )),
                        Err(error) => Err((error.into(), None)),
                    };
                }
                let mut clocks = timed.imbuement_clocks();
                let Some(clock) = clocks
                    .get_mut(&session)
                    .filter(|clock| clock.revision == revision)
                else {
                    continue 'sample;
                };
                let now = self.owner_now().get();
                match write {
                    Ok(ImbuementCheckpointOutcome::Committed) => {
                        if let Some(writing) = writing {
                            writing.imbuements_debited(&request.changes);
                        }
                        clock.confirm(now, &request);
                    }
                    Ok(ImbuementCheckpointOutcome::StaleWorn(worn)) => {
                        clock.discard_stale_receipt(now, worn);
                    }
                    Err(error) => {
                        clock.fail_write(now);
                        return Err((error.into(), clock.fallback_worn()));
                    }
                }
                revision = timed.next_imbuement_revision();
                clock.revision = revision;
                attempts += 1;
                pending = if attempts == 1 { stage(clock)? } else { None };
            }
            if let Some(error) = read_error {
                return Err((ClockCheckpointError::WornImbuementRead(error), None));
            }
            {
                let clocks = timed.imbuement_clocks();
                let Some(clock) = clocks
                    .get(&session)
                    .filter(|clock| clock.revision == revision)
                else {
                    continue 'sample;
                };
                if !clock.refresh_equipment {
                    return Ok(());
                }
            }
            let refreshed = self
                .refresh_clock_equipment_effects(
                    actor,
                    session,
                    fence.item_fence(),
                    house_origin.is_some(),
                )
                .await
                .and_then(|installed| {
                    (installed || house_origin.is_some())
                        .then_some(())
                        .ok_or_else(|| ClockCheckpointError::rejected("imbuement effects install"))
                });
            // A committed delete has already removed the occurrence from live
            // reads. Publish the same confirmed worn rows if the refresh failed.
            let clocks = timed.imbuement_clocks();
            return ImbuementClock::finish_refresh(
                refreshed,
                clocks
                    .get(&session)
                    .filter(|clock| clock.revision == revision),
            );
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static FAIL_NEXT_WORN_IMBUEMENT_READ: std::cell::Cell<bool>;
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn seed_pending_imbuement_for_test(
        &self,
        session: GameSessionId,
        pending: ImbuementCheckpoint,
    ) {
        let timed = &self.states.timed_items;
        let mut clocks = timed.imbuement_clocks();
        let mut clock = ImbuementClock::new(0, timed.next_imbuement_revision());
        clock.pending = Some(pending);
        clock.fail_write(0);
        clocks.insert(session, clock);
    }
}

//! Core part of `gameplay_transport::connection::serve::integrity`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use std::time::Duration;
use tokio::time::Instant;

// Aggregate connection ceiling, deliberately above the existing 25/s per-mechanic limits
// so legitimate combinations and short bursts fit. Mechanic clocks remain authoritative.
pub const COMMANDS_PER_SECOND: usize = 100;

pub const WINDOW: Duration = Duration::from_secs(1);

// REPORT_ONLY: eight existing refusals in a sliding second suggest a burst.
// These thresholds never decide command admission, outcomes or sanctions.
const DETECT_WINDOW: Duration = Duration::from_secs(1);

const DETECT_THRESHOLDS: [usize; 3] = [8, 8, 8]; // cadence, use/cast exhaust, reach

const DETECT_SLOTS: usize = 8;

#[derive(Default)]
pub struct Detector {
    recent: [[Option<Instant>; DETECT_SLOTS]; 3],
    cursors: [usize; 3],
}

impl Detector {
    pub fn observe(&mut self, kind: usize, now: Instant) -> bool {
        let cursor = self.cursors[kind];
        self.recent[kind][cursor] = Some(now);
        self.cursors[kind] = (cursor + 1) % DETECT_THRESHOLDS[kind];
        self.recent[kind][self.cursors[kind]]
            .is_some_and(|oldest| now.saturating_duration_since(oldest) < DETECT_WINDOW)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Counts {
    pub flood: u64,
    pub cadence: u64,
    pub exhaust: u64,
    pub reach: u64,
    signals: [bool; 3],
}

impl Counts {
    pub fn any(&self) -> bool {
        self.flood != 0 || self.cadence != 0 || self.exhaust != 0 || self.reach != 0
    }

    fn emit(&self) {
        // Closed numeric schema: no account, actor, session, command payload, coordinates,
        // name or other player-supplied text. At most one line per sliding second, including connection teardown.
        crate::gameplay_transport::operator_event(&format!(
            "event=command_integrity mode=REPORT_ONLY flood={} cadence={} exhaust={} reach={} cadence_signal={} exhaust_signal={} reach_signal={}",
            self.flood,
            self.cadence,
            self.exhaust,
            self.reach,
            u8::from(self.signals[0]),
            u8::from(self.signals[1]),
            u8::from(self.signals[2])
        ));
    }
}

pub struct Integrity {
    // Boxed: the window moves through several connection futures and must not grow them.
    recent: Box<[Option<Instant>; COMMANDS_PER_SECOND]>,
    cursor: usize,
    pub counts: Counts,
    detector: Box<Detector>,
    pub emitted_at: Option<Instant>,
    observed_at: Option<Instant>,
}

impl Default for Integrity {
    fn default() -> Self {
        Self {
            recent: Box::new([None; COMMANDS_PER_SECOND]),
            cursor: 0,
            counts: Counts::default(),
            detector: Box::default(),
            emitted_at: None,
            observed_at: None,
        }
    }
}

impl Integrity {
    pub fn due(&self, now: Instant) -> Option<Instant> {
        self.recent[self.cursor]
            .map(|at| at + WINDOW)
            .filter(|due| *due > now)
    }

    pub fn charge(&mut self, now: Instant) {
        self.recent[self.cursor] = Some(now);
        self.cursor = (self.cursor + 1) % COMMANDS_PER_SECOND;
    }

    /// Reserve the next limited slot for a retry that must reach ingress before a ready holder turn.
    /// The slot retains its scheduled timestamp so subsequent admissions still pay for the retry.
    pub fn reserve_if_delayed_past(&mut self, cutoff: Instant) -> bool {
        let now = Instant::now();
        let Some(due) = self.due(now).filter(|due| *due >= cutoff) else {
            return false;
        };
        self.counts.flood = self.counts.flood.saturating_add(1);
        self.flush(now);
        self.charge(due);
        true
    }

    /// Returns whether this network command exceeded the sliding window. Even refused
    /// commands and retained replays consume capacity, preventing a cheap-response flood.
    pub async fn admit(&mut self) -> bool {
        let now = Instant::now();
        let due = self.due(now);
        if let Some(due) = due {
            self.counts.flood = self.counts.flood.saturating_add(1);
            self.flush(now);
            tokio::time::sleep_until(due).await;
        }
        self.charge(Instant::now());
        due.is_some()
    }

    pub fn observe(&mut self, dispatch: &Dispatch) {
        let (counter, kind) = match dispatch {
            Dispatch::Step(outcome, _) if outcome.disposition == StepDisposition::TooEarly => {
                (&mut self.counts.cadence, 0)
            }
            Dispatch::Use(outcome) if outcome.disposition == UseDisposition::Exhausted => {
                (&mut self.counts.exhaust, 1)
            }
            Dispatch::Spell(outcome)
            | Dispatch::ParameterSpell(outcome, _)
            | Dispatch::Chat(_, Some(outcome))
                if outcome.disposition == SpellCastDisposition::CoolingDown =>
            {
                (&mut self.counts.exhaust, 1)
            }
            Dispatch::Use(outcome) if outcome.disposition == UseDisposition::TooFar => {
                (&mut self.counts.reach, 2)
            }
            Dispatch::Spell(outcome)
            | Dispatch::ParameterSpell(outcome, _)
            | Dispatch::Chat(_, Some(outcome))
                if outcome.disposition == SpellCastDisposition::TargetIllegal =>
            {
                (&mut self.counts.reach, 2)
            }
            Dispatch::Attack(AttackIntentDisposition::TargetNotVisible)
            | Dispatch::ItemMove(ItemMoveOutcome::TooFar, _, _)
            | Dispatch::UseItem(OpenDecision::TooFar, _) => (&mut self.counts.reach, 2),
            _ => return,
        };
        *counter = counter.saturating_add(1);
        let now = Instant::now();
        self.observed_at.get_or_insert(now);
        self.counts.signals[kind] |= self.detector.observe(kind, now);
        self.flush(now);
    }

    pub fn take(&mut self, now: Instant) -> Option<Counts> {
        // Coalesce the initial refusal burst so its signal can accompany the first line.
        if self.emitted_at.is_none()
            && self.counts.flood == 0
            && !self.counts.signals.into_iter().any(|signal| signal)
            && self
                .observed_at
                .is_some_and(|at| now.saturating_duration_since(at) < WINDOW)
        {
            return None;
        }
        if !self.counts.any()
            || self
                .emitted_at
                .is_some_and(|at| now.saturating_duration_since(at) < WINDOW)
        {
            return None;
        }
        self.emitted_at = Some(now);
        Some(std::mem::take(&mut self.counts))
    }

    fn flush(&mut self, now: Instant) {
        if let Some(event) = self.take(now) {
            event.emit();
        }
    }
}

impl Drop for Integrity {
    fn drop(&mut self) {
        // Flush a short first burst, but never bypass a previous line's rate cap.
        if self.emitted_at.is_none() && self.counts.any() {
            self.counts.emit();
        } else {
            self.flush(Instant::now());
        }
    }
}

pub fn has_typed_guard_refusal(command_type: u32) -> bool {
    crate::durability::command_replay::ReceiptKey::covers(command_type)
        || crate::gameplay_transport::item_forge::is_command(command_type)
        || command_type == u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL)
}

// Use the command's typed refusal when available. No authority method or side effect runs.
pub fn refusal(selected: &SelectedCapabilities, command_type: u32) -> Dispatch {
    if !selected.command_selected(command_type) {
        return Dispatch::Reply(CommandStatus::Rejected, Vec::new());
    }
    let payload = match command_type {
        kind if kind == u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL) => {
            return Dispatch::Reply(
                CommandStatus::Accepted,
                vec![oteryn_protocol_oteryn::mail::MailOutcome::Rejected as u8],
            );
        }
        kind if crate::gameplay_transport::item_forge::is_command(kind)
            && selected
                .contains(oteryn_protocol_oteryn::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1) =>
        {
            oteryn_protocol_oteryn::item_forge::RefusalReason::Busy
                .encode()
                .to_vec()
        }
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
            encode_step_outcome(&selected.to_vec(), StepDisposition::TooEarly, 0)
        }
        oteryn_protocol_oteryn::house_rotation::COMMAND => {
            return Dispatch::Reply(
                CommandStatus::Accepted,
                oteryn_protocol_oteryn::house_rotation::Reply::Applied(UseDisposition::Rejected)
                    .encode()
                    .unwrap_or_default(),
            );
        }
        oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE
        | oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT => {
            encode_use_result(UseDisposition::Rejected).unwrap_or_default()
        }
        oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT => {
            return Dispatch::Reply(
                CommandStatus::Accepted,
                encode_spell_cast_result(SpellCastDisposition::CoolingDown),
            );
        }
        oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT => {
            return Dispatch::ItemMove(ItemMoveOutcome::Rejected, Vec::new(), None);
        }
        // The release did not start. An empty refusal would not tell the player to try again.
        COMMAND_TYPE_LOGOUT_INTENT => encode_logout_result(LogoutResult::Busy).unwrap_or_default(),
        _ => Vec::new(),
    };
    Dispatch::Reply(CommandStatus::Rejected, payload)
}

// Test-only access to the real observer; no detector API is exposed to production callers.
#[cfg(any(test, feature = "test-support"))]
impl Dispatch {
    pub fn sec1_detect_probe() -> impl FnMut(&Dispatch) -> ([bool; 3], usize) {
        let mut gate = Integrity::default();
        // Retain the coalesced report for assertions rather than writing it to stderr.
        gate.emitted_at = Some(Instant::now());
        move |dispatch| {
            gate.observe(dispatch);
            (
                gate.counts.signals,
                std::mem::size_of_val(&gate)
                    + std::mem::size_of_val(&*gate.recent)
                    + std::mem::size_of_val(&*gate.detector),
            )
        }
    }
}

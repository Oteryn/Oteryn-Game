//! Core part of `gameplay_transport::composed_admission::release_deferred`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::sync::Mutex as StdMutex;
use std::time::Duration;
use std::time::Instant;

/// A stuck release reports each reason at most once per this interval; the next report
/// carries how many were suppressed meanwhile.
pub const REPORT_INTERVAL: Duration = Duration::from_secs(10);

/// Closed set of the steps that put off the release of an expired grace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferReason {
    SessionMoved,
    FactsUnavailable,
    InFight,
    DeathSettlement,
    ActivityHeld,
    ActivityHandoff,
    ActivityReturn,
    TimedEquipment,
    CommandFollowUp,
    ItemEffects,
    FenceWait,
    FenceRefused,
    SpellSave,
    MonkSave,
    GourmetCheckpoint,
    ConditionsSave,
    PositionPending,
    KillsDeferred,
    ListSave,
    UnendedUnknown,
    NotExpired,
    ReleaseUnknown,
    AttemptsExhausted,
}

pub const REASONS: usize = DeferReason::AttemptsExhausted as usize + 1;

impl DeferReason {
    pub const fn token(self) -> &'static str {
        match self {
            Self::SessionMoved => "session_moved",
            Self::FactsUnavailable => "facts_unavailable",
            Self::InFight => "in_fight",
            Self::DeathSettlement => "death_settlement",
            Self::ActivityHeld => "activity_held",
            Self::ActivityHandoff => "activity_handoff",
            Self::ActivityReturn => "activity_return",
            Self::TimedEquipment => "timed_equipment",
            Self::CommandFollowUp => "command_follow_up",
            Self::ItemEffects => "item_effects",
            Self::FenceWait => "fence_wait",
            Self::FenceRefused => "fence_refused",
            Self::SpellSave => "spell_save",
            Self::MonkSave => "monk_save",
            Self::GourmetCheckpoint => "gourmet_checkpoint",
            Self::ConditionsSave => "conditions_save",
            Self::PositionPending => "position_pending",
            Self::KillsDeferred => "kills_deferred",
            Self::ListSave => "list_save",
            Self::UnendedUnknown => "unended_unknown",
            Self::NotExpired => "not_expired",
            Self::ReleaseUnknown => "release_unknown",
            Self::AttemptsExhausted => "attempts_exhausted",
        }
    }
}

/// Last report and suppressed count per reason.
#[derive(Clone, Copy)]
pub struct Slot {
    pub last: Option<Instant>,
    pub suppressed: u64,
}

static LIMITER: StdMutex<[Slot; REASONS]> = StdMutex::new(
    [Slot {
        last: None,
        suppressed: 0,
    }; REASONS],
);

/// `Some(suppressed)` when `reason` may report at `now`, counting a suppressed one otherwise.
pub fn admit(slots: &mut [Slot; REASONS], reason: DeferReason, now: Instant) -> Option<u64> {
    let slot = slots.get_mut(reason as usize)?;
    if slot
        .last
        .is_some_and(|last| now.duration_since(last) < REPORT_INTERVAL)
    {
        slot.suppressed = slot.suppressed.saturating_add(1);
        return None;
    }
    slot.last = Some(now);
    Some(std::mem::take(&mut slot.suppressed))
}

/// The expired grace being released: its fixed deadline and the generations it ran under.
#[derive(Clone, Copy)]
pub struct ExpiredGrace {
    pub grace_deadline: i64,
    pub control_loss_epoch: u64,
    pub connection_generation: u64,
}

pub fn release_deferred_line(
    reason: DeferReason,
    grace: ExpiredGrace,
    attempts: u32,
    suppressed: u64,
    now_unix_ms: u64,
) -> oteryn_error_codes::Line<'static> {
    let deadline_ms = u64::try_from(grace.grace_deadline)
        .unwrap_or(0)
        .saturating_mul(1_000);
    oteryn_error_codes::Line::new(
        oteryn_error_codes::Level::Warn,
        "gameplay_transport",
        "release_deferred",
    )
    .field(
        "reason",
        oteryn_error_codes::FieldValue::Token(reason.token()),
    )
    .field(
        "waited_ms",
        oteryn_error_codes::FieldValue::U64(now_unix_ms.saturating_sub(deadline_ms)),
    )
    .field(
        "attempts",
        oteryn_error_codes::FieldValue::U64(u64::from(attempts)),
    )
    .field(
        "control_loss_epoch",
        oteryn_error_codes::FieldValue::U64(grace.control_loss_epoch),
    )
    .field(
        "connection_generation",
        oteryn_error_codes::FieldValue::U64(grace.connection_generation),
    )
    .field(
        "suppressed",
        oteryn_error_codes::FieldValue::U64(suppressed),
    )
}

/// Reports one deferral of an expired grace release, rate-limited per reason. `waited_ms`
/// counts from the grace deadline, so it keeps growing across the lifecycle's re-runs.
pub fn report_release_deferred(reason: DeferReason, grace: Option<ExpiredGrace>, attempts: u32) {
    let Some(grace) = grace else {
        return;
    };
    let suppressed = {
        let Ok(mut slots) = LIMITER.lock() else {
            return;
        };
        admit(&mut slots, reason, Instant::now())
    };
    let Some(suppressed) = suppressed else {
        return;
    };
    let now_unix_ms = oteryn_error_codes::unix_ms();
    let trace = super::super::connection::diagnostic_connection_trace()
        .map(super::super::format_connection_trace);
    let mut line = release_deferred_line(reason, grace, attempts, suppressed, now_unix_ms);
    if let Some(trace) = trace.as_deref() {
        line = line.trace(trace);
    }
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

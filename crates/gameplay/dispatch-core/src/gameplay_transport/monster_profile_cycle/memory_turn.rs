//! Core part of `gameplay_transport::monster_profile_cycle::memory_turn`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::source_items::SOURCE_CASTS;
use super::*;
use crate::durability::creature_source_items::CapturedCreatureCast;
use crate::durability::monster_turn_facts::MonsterTurnFacts;

/// Environment variable of the `serve` process. Only exactly `0` returns to the
/// database turn; unset or any other value runs monster and NPC turns from memory.
pub const MONSTER_TURN_MEMORY_ENV: &str = "OTERYN_MONSTER_TURN_MEMORY";

/// How long a Channel with too much Ground keeps the database turn.
const REFUSAL_HOLD: std::time::Duration = std::time::Duration::from_secs(60);

/// After a failed read turns run on the copy they have, or on the database
/// without one, for this long. Monsters never stand still for a lost read.
const READ_RETRY: std::time::Duration = std::time::Duration::from_secs(1);

/// A turn trusts the refresh beside it only while that one is alive and the copy
/// is not older than this; otherwise the turn reads its own copy first.
const REFRESH_ALIVE: std::time::Duration = std::time::Duration::from_secs(3);

/// The shortest time between two log lines about casts that found the queue full.
pub const DROPPED_CASTS_LOG_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

pub fn switch(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|value| value != "0")
}

/// Read once and fixed for the process.
pub fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| switch(std::env::var_os(MONSTER_TURN_MEMORY_ENV).as_deref()))
}

/// Whether this owner's turns read the facts in memory.
pub fn reads_memory(states: &ChannelSpellStates, room: &QualifiedNativeEntryRoom) -> bool {
    states
        .native_profile_pass
        .memory_turn_override()
        .unwrap_or_else(enabled)
        && room.pinned_activity_source_room().is_none()
        && room.source_world().is_none()
        && matches!(
            room.movement_cells().index(),
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
        )
}

/// What the profile owner keeps between turns from memory.
#[derive(Debug, Default)]
pub struct MemoryTurnState {
    pub facts: Option<Arc<MonsterTurnFacts>>,
    fresh: bool,
    /// The last sign of the refresh beside the turns.
    refreshed: Option<std::time::Instant>,
    /// When this Channel's Ground last was more than a copy may hold.
    refused_at: Option<std::time::Instant>,
    failed_at: Option<std::time::Instant>,
    casts: std::collections::VecDeque<Arc<CapturedCreatureCast>>,
    /// Casts that found the queue full and are in no log line yet.
    dropped_casts: u64,
    dropped_casts_logged_at: Option<std::time::Instant>,
    #[cfg(any(test, feature = "test-support"))]
    pub enabled: Option<bool>,
}

impl MemoryTurnState {
    /// Count casts that found the queue full. Returns the count for a log line, at most
    /// once per [`DROPPED_CASTS_LOG_EVERY`]; the casts between two lines are in the next.
    pub fn note_dropped_casts(&mut self, dropped: usize, now: std::time::Instant) -> Option<u64> {
        if dropped == 0 {
            return None;
        }
        self.dropped_casts = self
            .dropped_casts
            .saturating_add(u64::try_from(dropped).unwrap_or(u64::MAX));
        if self
            .dropped_casts_logged_at
            .is_some_and(|at| now.saturating_duration_since(at) < DROPPED_CASTS_LOG_EVERY)
        {
            return None;
        }
        self.dropped_casts_logged_at = Some(now);
        Some(std::mem::take(&mut self.dropped_casts))
    }
}

impl retained::ProfilePassOwner {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_memory_turn(&mut self, enabled: bool) {
        self.memory.enabled = Some(enabled);
        if !enabled {
            // The switch is fixed for the process: with it off no copy is ever read.
            self.memory.facts = None;
        }
    }

    /// The copy held serves the next turn once more, as one just read does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn serve_turn_facts_again(&mut self) {
        self.memory.fresh = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn memory_turn_override(&self) -> Option<bool> {
        self.memory.enabled
    }

    #[cfg(not(any(test, feature = "test-support")))]
    pub const fn memory_turn_override(&self) -> Option<bool> {
        None
    }

    pub fn turn_facts(&self) -> Option<Arc<MonsterTurnFacts>> {
        self.memory.facts.clone()
    }

    pub fn install_turn_facts(&mut self, facts: Option<Arc<MonsterTurnFacts>>) {
        // Two reads may overlap; the later one stays.
        if let (Some(new), Some(held)) = (&facts, &self.memory.facts)
            && held.read_after(new)
        {
            return;
        }
        self.memory.refused_at = facts.is_none().then(std::time::Instant::now);
        self.memory.failed_at = None;
        self.memory.facts = facts;
        self.memory.fresh = true;
    }

    pub fn note_failed_read(&mut self) {
        self.memory.failed_at = Some(std::time::Instant::now());
    }

    pub fn read_failed(&self) -> bool {
        self.memory
            .failed_at
            .is_some_and(|at| at.elapsed() < READ_RETRY)
    }

    /// A turn met a rule that needs its rows: the turns after it run on the
    /// database, and a new copy is tried a second later.
    pub fn database_turn_held(&self) -> bool {
        self.memory
            .facts
            .as_ref()
            .is_some_and(|facts| facts.database_required() && facts.age() < READ_RETRY)
    }

    pub fn note_refresh(&mut self) {
        self.memory.refreshed = Some(std::time::Instant::now());
    }

    pub fn refresher_runs(&self) -> bool {
        self.memory
            .refreshed
            .is_some_and(|at| at.elapsed() < REFRESH_ALIVE)
    }

    /// Whether the held copy is complete and kept current beside the turns.
    pub fn refreshed_beside(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.refresher_runs()
            && self.memory.facts.as_ref().is_some_and(|facts| {
                facts.matches(runtime)
                    && facts.age() < REFRESH_ALIVE
                    && !facts.has_misses()
                    && !facts.database_required()
            })
    }

    /// Turns stay on the database for a while: the refused read visited the whole
    /// Ground, and one item less would not change its answer.
    pub fn facts_refused(&self) -> bool {
        self.memory
            .refused_at
            .is_some_and(|at| at.elapsed() < REFUSAL_HOLD)
    }

    pub fn take_fresh_facts(&mut self) -> bool {
        std::mem::take(&mut self.memory.fresh)
    }

    /// Fields are decoration of a fight, not value: past the bound new ones are
    /// dropped, so a long database outage cannot grow the queue.
    pub fn queue_source_casts(&mut self, casts: Vec<CapturedCreatureCast>) {
        let free = SOURCE_CASTS.saturating_sub(self.memory.casts.len());
        let dropped = casts.len().saturating_sub(free);
        if let Some(count) = self
            .memory
            .note_dropped_casts(dropped, std::time::Instant::now())
        {
            oteryn_error_codes::emit(
                "oteryn-game-server",
                &oteryn_error_codes::Line::new(
                    oteryn_error_codes::Level::Warn,
                    "gameplay_transport",
                    "monster_field_casts_dropped",
                )
                .field("count", oteryn_error_codes::FieldValue::U64(count))
                .field(
                    "limit",
                    oteryn_error_codes::FieldValue::U64(SOURCE_CASTS as u64),
                ),
            );
        }
        self.memory
            .casts
            .extend(casts.into_iter().take(free).map(Arc::new));
    }

    pub fn has_source_casts(&self) -> bool {
        !self.memory.casts.is_empty()
    }

    pub fn next_source_cast(&self) -> Option<Arc<CapturedCreatureCast>> {
        self.memory.casts.front().cloned()
    }

    pub fn finish_source_cast(&mut self, cast: &Arc<CapturedCreatureCast>) {
        if self
            .memory
            .casts
            .front()
            .is_some_and(|front| Arc::ptr_eq(front, cast))
        {
            self.memory.casts.pop_front();
        }
    }
}

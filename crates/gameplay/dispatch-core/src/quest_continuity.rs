use oteryn_protocol_oteryn::quest_log::{
    MAX_QUEST_LOG_QUERIES_PER_SECOND, MAX_TRACKED_MISSIONS, MAX_TRACKED_QUESTS, TrackedMission,
};
use tokio::time::{Duration, Instant};

/// `QUESTGATE0-RL-09`: queries per [`QUEST_LOG_QUERY_WINDOW`].
pub const QUEST_LOG_QUERY_WINDOW: Duration = Duration::from_secs(1);
/// The sliding window of `QUESTGATE0-RL-09`: the instants of the last queries. `Copy` so it
/// travels with the session continuity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryWindow([Option<Instant>; MAX_QUEST_LOG_QUERIES_PER_SECOND]);

impl QueryWindow {
    pub const EMPTY: Self = Self([None; MAX_QUEST_LOG_QUERIES_PER_SECOND]);

    /// Whether one more query fits the window ending at `now`; if so it is recorded.
    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < QUEST_LOG_QUERY_WINDOW)
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

/// The tracked quest indexes in the order the client tracked them: at most `QUESTGATE0-RL-06`,
/// distinct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedQuests {
    indexes: [u32; MAX_TRACKED_QUESTS],
    len: usize,
}

impl TrackedQuests {
    pub const NONE: Self = Self {
        indexes: [0; MAX_TRACKED_QUESTS],
        len: 0,
    };

    /// `None` over the bound; the query codec already refuses it and repeated indexes.
    pub fn new(indexes: &[u32]) -> Option<Self> {
        let mut tracked = Self::NONE;
        tracked
            .indexes
            .get_mut(..indexes.len())?
            .copy_from_slice(indexes);
        tracked.len = indexes.len();
        Some(tracked)
    }

    pub fn as_slice(&self) -> &[u32] {
        &self.indexes[..self.len]
    }
}

/// The mission selection survives connection replacement like the legacy tracker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedMissions {
    pairs: [TrackedMission; MAX_TRACKED_MISSIONS],
    len: usize,
}

impl TrackedMissions {
    const NONE: Self = Self {
        pairs: [TrackedMission {
            quest_index: 0,
            mission_index: 0,
        }; MAX_TRACKED_MISSIONS],
        len: 0,
    };

    pub fn new(pairs: &[TrackedMission]) -> Option<Self> {
        let mut tracked = Self::NONE;
        tracked.pairs.get_mut(..pairs.len())?.copy_from_slice(pairs);
        tracked.len = pairs.len();
        Some(tracked)
    }

    pub fn as_slice(&self) -> &[TrackedMission] {
        &self.pairs[..self.len]
    }
}

/// What one GameSession keeps of its quest log across connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuestLogContinuity {
    /// The highest domain 16 revision the session may have seen.
    pub revision: u64,
    pub tracked: TrackedQuests,
    pub missions: TrackedMissions,
    pub queries: QueryWindow,
}

impl QuestLogContinuity {
    pub const FRESH: Self = Self {
        revision: 0,
        tracked: TrackedQuests::NONE,
        missions: TrackedMissions::NONE,
        queries: QueryWindow::EMPTY,
    };
}

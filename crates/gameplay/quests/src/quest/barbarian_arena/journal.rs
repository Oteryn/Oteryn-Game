//! QuestLog binding for the native arena rank lifecycle.
//! Crystal 201189f sets stage 1 after payment in halvar.lua:100-106 and
//! stage 2 on the final exit in movements_arena_pit.lua:44-47.
pub const QUEST: &str = "oteryn:quest.the_ultimate_challenges";
const SOURCES: [&str; 3] = [
    "canary:quest-progress/quest/u8_0/barbarian_arena/quest_log_greenhorn",
    "canary:quest-progress/quest/u8_0/barbarian_arena/quest_log_scrapper",
    "canary:quest-progress/quest/u8_0/barbarian_arena/quest_log_warlord",
];

/// Ranks are entered in order and their paid starts survive failed attempts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RankProgress {
    entered: u8,
    completed: u8,
}

impl RankProgress {
    pub fn observe(&mut self, entered: u8, completed: u8) -> bool {
        let next = Self {
            entered: self.entered.max(entered).max(completed),
            completed: self.completed.max(completed),
        };
        let changed = *self != next;
        *self = next;
        changed
    }

    pub fn merge(&mut self, other: Self) {
        self.observe(other.entered, other.completed);
    }

    pub fn track_value(self, track: &str) -> Option<i64> {
        let suffix = track.strip_prefix("oteryn:")?;
        let rank = SOURCES
            .iter()
            .position(|source| source.strip_prefix("canary:") == Some(suffix))?
            + 1;
        Some(if rank <= usize::from(self.completed) {
            2
        } else {
            i64::from(rank <= usize::from(self.entered))
        })
    }

    pub fn is_complete(self) -> bool {
        usize::from(self.completed) == SOURCES.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_journal_progress_is_monotonic_across_replays_and_failed_runs() {
        let mut progress = RankProgress::default();
        let tracks = SOURCES.map(|source| source.replacen("canary:", "oteryn:", 1));
        let values =
            |progress: RankProgress| tracks.each_ref().map(|track| progress.track_value(track));
        assert_eq!(values(progress), [Some(0), Some(0), Some(0)]);
        assert!(progress.observe(1, 0));
        assert!(!progress.observe(0, 0));
        assert_eq!(values(progress), [Some(1), Some(0), Some(0)]);
        assert!(progress.observe(2, 1));
        assert!(!progress.observe(1, 0));
        assert_eq!(values(progress), [Some(2), Some(1), Some(0)]);
        assert!(progress.observe(3, 2));
        assert_eq!(values(progress), [Some(2), Some(2), Some(1)]);
        assert!(!progress.is_complete());
        assert!(progress.observe(0, 3));
        assert_eq!(values(progress), [Some(2), Some(2), Some(2)]);
        assert!(progress.is_complete());
    }
}

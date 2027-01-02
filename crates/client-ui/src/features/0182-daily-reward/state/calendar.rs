//! The reward calendar: one reward a day over a fixed number of days. The server has no message
//! for it yet, so a game never gets one.
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardKind {
    PreyWildcards,
    CosmeticTokens,
    HuntingTaskPoints,
    Presents,
    Onslaught,
    BountyPoints,
    Transcendence,
    Loot,
    WeaponProficiencyXp,
    Momentum,
    Ruse,
    BestiaryProgress,
    Amplification,
    BountyTaskXp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardAmount {
    Count(u32),
    /// A bonus in tenths of a percent.
    Tenths(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reward {
    pub kind: RewardKind,
    pub amount: RewardAmount,
    /// How long a bonus lasts; 0 for a reward that the player keeps.
    pub minutes: u32,
}

/// What the player can do with a day. The seconds count from [`Calendar::received`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayState {
    Claimed,
    Missed,
    /// Can be claimed for this long.
    Open {
        seconds: u64,
    },
    /// The next day; it opens after this long.
    Next {
        seconds: u64,
    },
    Later,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarDay {
    /// 1 to 12.
    pub month: u8,
    pub day: u8,
    pub rewards: Vec<Reward>,
    pub today: bool,
    pub state: DayState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calendar {
    pub days: Vec<CalendarDay>,
    /// The claimed days that give the end reward.
    pub goal: u32,
    pub bonus_percent: u32,
    pub received: Instant,
}

impl Calendar {
    /// The goal of the usual calendar.
    pub const GOAL: u32 = 30;

    #[must_use]
    pub fn claimed(&self) -> u32 {
        let claimed = self
            .days
            .iter()
            .filter(|day| day.state == DayState::Claimed);
        u32::try_from(claimed.count()).unwrap_or(u32::MAX)
    }
}

/// What is left at `now` of a time that came with the calendar. It stops at zero: only the server
/// changes the state of a day.
#[must_use]
pub fn seconds_left(seconds: u64, received: Instant, now: Instant) -> u64 {
    seconds.saturating_sub(now.saturating_duration_since(received).as_secs())
}

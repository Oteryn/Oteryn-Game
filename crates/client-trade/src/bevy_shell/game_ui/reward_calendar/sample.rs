//! A calendar with every state of a day, for the tests and the preview of the window. Nothing in
//! a game uses it.
use oteryn_client_ui::daily_reward::{
    Calendar, CalendarDay, DailyRewardPanel, DayState, Reward, RewardAmount, RewardKind,
};
use std::time::Instant;

/// The place of 10 December, the day that the sample takes for today.
pub const TODAY: usize = 9;
const HOUR: u64 = 60 * 60;

fn count(kind: RewardKind, count: u32) -> Reward {
    Reward {
        kind,
        amount: RewardAmount::Count(count),
        minutes: 0,
    }
}
/// A bonus of two hours.
fn bonus(kind: RewardKind, tenths: u32) -> Reward {
    Reward {
        kind,
        amount: RewardAmount::Tenths(tenths),
        minutes: 120,
    }
}
fn bundle() -> Vec<Reward> {
    vec![
        bonus(RewardKind::Onslaught, 15),
        bonus(RewardKind::Ruse, 15),
        bonus(RewardKind::Momentum, 60),
        bonus(RewardKind::Transcendence, 4),
        bonus(RewardKind::Amplification, 90),
    ]
}
fn big_bundle() -> Vec<Reward> {
    let mut rewards = vec![
        bonus(RewardKind::Loot, 500),
        bonus(RewardKind::BountyTaskXp, 1000),
        bonus(RewardKind::WeaponProficiencyXp, 1000),
        bonus(RewardKind::BestiaryProgress, 500),
    ];
    rewards.extend(bundle());
    rewards
}

/// The rewards from 1 December to 7 January.
fn rewards() -> Vec<Vec<Reward>> {
    use RewardKind::*;
    let tokens = || vec![count(CosmeticTokens, 5)];
    let wildcards = || vec![count(PreyWildcards, 3)];
    let hunting = || vec![count(HuntingTaskPoints, 1000)];
    let bounty = || vec![count(BountyPoints, 200)];
    let weapon = || vec![bonus(WeaponProficiencyXp, 1000)];
    let loot = || vec![bonus(Loot, 500)];
    let bestiary = || vec![bonus(BestiaryProgress, 500)];
    let task = || vec![bonus(BountyTaskXp, 1000)];
    vec![
        tokens(),
        weapon(),
        hunting(),
        vec![bonus(Transcendence, 10)],
        tokens(),
        vec![count(Presents, 2)],
        loot(),
        wildcards(),
        vec![bonus(Onslaught, 40)],
        tokens(),
        bestiary(),
        tokens(),
        bounty(),
        bundle(),
        tokens(),
        vec![bonus(Momentum, 130)],
        wildcards(),
        task(),
        tokens(),
        vec![bonus(Amplification, 250)],
        bounty(),
        loot(),
        wildcards(),
        weapon(),
        hunting(),
        bundle(),
        tokens(),
        vec![bonus(Ruse, 35)],
        tokens(),
        loot(),
        wildcards(),
        task(),
        hunting(),
        bundle(),
        bounty(),
        bestiary(),
        tokens(),
        big_bundle(),
    ]
}

/// The 38 days as they stand on 10 December: six claimed, two missed, yesterday still open.
pub fn calendar(received: Instant) -> Calendar {
    let days = (0..)
        .zip(1_u8..)
        .zip(rewards())
        .map(|((index, number), rewards): ((usize, u8), _)| CalendarDay {
            month: if number <= 31 { 12 } else { 1 },
            day: if number <= 31 { number } else { number - 31 },
            rewards,
            today: index == TODAY,
            state: match index {
                0..=5 => DayState::Claimed,
                6 | 7 => DayState::Missed,
                8 => DayState::Open { seconds: 20 * HOUR },
                TODAY => DayState::Open { seconds: 44 * HOUR },
                10 => DayState::Next { seconds: 20 * HOUR },
                _ => DayState::Later,
            },
        })
        .collect();
    Calendar {
        days,
        goal: Calendar::GOAL,
        bonus_percent: 2,
        received,
    }
}

/// The daily reward panel with the open calendar and a closed reward wall.
pub fn panel(received: Instant) -> DailyRewardPanel {
    DailyRewardPanel {
        selected: true,
        calendar: Some(calendar(received)),
        calendar_open: true,
        ..Default::default()
    }
}

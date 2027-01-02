use super::*;
use std::time::{Duration, Instant};

fn day(state: DayState) -> CalendarDay {
    CalendarDay {
        month: 12,
        day: 1,
        rewards: vec![Reward {
            kind: RewardKind::CosmeticTokens,
            amount: RewardAmount::Count(5),
            minutes: 0,
        }],
        today: false,
        state,
    }
}

#[test]
fn only_claimed_days_count_for_the_end_reward() {
    let calendar = Calendar {
        days: [
            DayState::Claimed,
            DayState::Missed,
            DayState::Claimed,
            DayState::Open { seconds: 0 },
            DayState::Next { seconds: 5 },
            DayState::Later,
        ]
        .map(day)
        .to_vec(),
        goal: Calendar::GOAL,
        bonus_percent: 2,
        received: Instant::now(),
    };
    assert_eq!(calendar.claimed(), 2);
    assert_eq!(calendar.goal, 30);
}

#[test]
fn a_time_counts_down_from_its_arrival_and_stops_at_zero() {
    let received = Instant::now();
    let after = |millis| seconds_left(90, received, received + Duration::from_millis(millis));
    assert_eq!(
        [0, 999, 1000, 89_000, 90_000, 500_000].map(after),
        [90, 90, 89, 1, 0, 0]
    );
    // A clock that reads an earlier moment adds nothing.
    assert_eq!(
        seconds_left(90, received + Duration::from_secs(9), received),
        90
    );
}

#[test]
fn a_new_panel_has_no_calendar() {
    let panel = DailyRewardPanel::default();
    assert!(panel.calendar.is_none() && !panel.calendar_open);
}

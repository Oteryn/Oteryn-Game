use super::*;
use crate::world_clock::TIBIAN_MINUTE_MS;

// Crystal the_order_of_the_falcon/actions_entrance.lua:9-12: the minutes 45 to 14 of a real
// hour are the World time from 18:00 to 06:00.
#[test]
fn a_night_gate_opens_over_midnight() {
    let night = WorldTime {
        from: 1_080,
        to: 360,
    };
    let at = |real_minute: u64| Some(real_minute * 60_000);
    for real_minute in [0, 14, 45, 59, 60, 105] {
        assert!(on_time(night, at(real_minute)), "{real_minute}");
    }
    for real_minute in [15, 30, 44, 75] {
        assert!(!on_time(night, at(real_minute)), "{real_minute}");
    }
    assert!(!on_time(night, None));
}

#[test]
fn a_day_gate_ends_before_its_last_minute() {
    let day = WorldTime {
        from: 360,
        to: 1_080,
    };
    assert!(on_time(day, Some(1_079 * TIBIAN_MINUTE_MS)));
    assert!(!on_time(day, Some(1_080 * TIBIAN_MINUTE_MS)));
}

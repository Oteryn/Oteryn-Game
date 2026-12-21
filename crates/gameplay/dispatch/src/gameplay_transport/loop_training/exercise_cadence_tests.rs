use super::*;
use oteryn_gameplay_foundation::scheduled_events::{content_schedule, test_clock};

type TestResult = Result<(), &'static str>;

const START: i64 = 1_731_369_600;
const END: i64 = 1_731_887_999;

fn window_charges(first: u64, now: u64, at: i64) -> Vec<(i64, u32)> {
    let mut next = first;
    let mut charges = Vec::new();
    for ticks_left in (1..=MAX_EXERCISE_CATCHUP_TICKS).rev() {
        let Some((following, second, rate)) =
            next_exercise_charge(next, now, at * 1_000_000, ticks_left)
        else {
            break;
        };
        charges.push((second, rate));
        next = following;
    }
    charges
}

#[test]
fn fast_exercise_live_cadence_spends_twice_as_many_charges_without_changing_gain_per_charge() {
    let _clock = test_clock::set(content_schedule().clone(), START);
    let normal = window_charges(0, 3_000_000, START - 4);
    let fast = window_charges(0, 3_000_000, START + 3);
    assert_eq!(normal.len(), 2);
    assert_eq!(fast.len(), 4);
    for (_, rate) in normal.into_iter().chain(fast) {
        assert_eq!(scale_gain(7, rate), 7);
    }
}

#[test]
fn fast_exercise_catchup_uses_each_ticks_utc_window() -> TestResult {
    let _clock = test_clock::set(content_schedule().clone(), START);
    let starting = window_charges(0, 5_000_000, START + 3);
    let ending = window_charges(0, 5_000_000, END + 3);
    assert_eq!(
        starting
            .iter()
            .map(|&(second, _)| second)
            .collect::<Vec<_>>(),
        [START - 2, START, START + 1, START + 2, START + 3]
    );
    assert_eq!(
        ending.iter().map(|&(second, _)| second).collect::<Vec<_>>(),
        [END - 2, END - 1, END, END + 1, END + 3]
    );
    assert_eq!(starting.last().ok_or("last opening charge")?.1, 100);
    assert_eq!(ending.last().ok_or("last closing charge")?.1, 100);
    // A charge queued before the opening edge keeps its ordinary interval.
    let now = 5_000_000;
    let unix_now = (START + 2) * 1_000_000;
    let mut due = 2_000_000;
    let mut deadlines = Vec::new();
    let mut gain = 0;
    while due <= now {
        let (next, _, rate) =
            next_exercise_charge(due, now, unix_now, 30).ok_or("exercise tick rates")?;
        deadlines.push(due);
        gain += scale_gain(7, rate);
        due = next;
    }
    assert_eq!(deadlines, [2_000_000, 4_000_000, 5_000_000]);
    assert_eq!((500 - deadlines.len(), gain), (497, 21));
    assert_eq!(due, 6_000_000);
    Ok(())
}

#[test]
fn fast_exercise_catchup_keeps_the_thirty_tick_limit() {
    let _clock = test_clock::set(content_schedule().clone(), START);
    let charges = window_charges(0, 60_000_000, START + 60);
    assert_eq!(charges.len(), 30);
    assert_eq!(charges.last(), Some(&(START + 29, 100)));
    assert_eq!(
        next_exercise_charge(30_000_000, 60_000_000, (START + 60) * 1_000_000, 0),
        None
    );
}

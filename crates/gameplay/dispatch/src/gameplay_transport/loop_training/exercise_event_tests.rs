#[test]
fn fast_exercise_catchup_uses_each_ticks_utc_window() -> Result<(), &'static str> {
    use oteryn_gameplay_foundation::scheduled_events::{content_schedule, test_clock};

    let event_start = 1_731_369_600;
    let now = 5_000_000;
    let unix_now = (event_start + 2) * 1_000_000;
    let _clock = test_clock::set(content_schedule().clone(), event_start + 2);
    let mut due = 2_000_000;
    let mut deadlines = Vec::new();
    let mut gain = 0;
    while due <= now {
        let (_, rates) =
            super::exercise_tick_rates(now, unix_now, due).ok_or("exercise tick rates")?;
        deadlines.push(due);
        gain += super::scale_gain(7, rates.skill);
        due += super::exercise_interval(rates.fast_exercise);
    }
    assert_eq!(deadlines, [2_000_000, 4_000_000, 5_000_000]);
    assert_eq!((500 - deadlines.len(), gain), (497, 21));
    assert_eq!(due, 6_000_000);
    Ok(())
}

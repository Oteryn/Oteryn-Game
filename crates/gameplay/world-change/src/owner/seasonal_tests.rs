use super::seasonal::*;

#[test]
fn seasonal_shared_phases_require_distinct_bosses_within_the_window() {
    let phases = [
        Phase {
            bosses: vec!["east".into(), "west".into()],
            window_ms: Some(300),
            delay_ms: 50,
            next_save: false,
        },
        Phase {
            bosses: vec!["final".into()],
            window_ms: None,
            delay_ms: 0,
            next_save: false,
        },
    ];
    let mut state = Progress::default();
    let timing = Timing {
        opens_at: 100,
        closes_at: 1000,
        bonus_until: 2000,
        next_save_at: 900,
    };
    assert!(state.credit(&phases, timing, 0, "east", 101));
    assert!(!state.credit(&phases, timing, 0, "east", 102));
    assert_eq!(state.active_phase(timing, 200), Some(0));
    assert!(state.credit(&phases, timing, 0, "west", 402));
    assert_eq!(state.active_phase(timing, 402), Some(0));
    assert!(state.credit(&phases, timing, 0, "east", 404));
    assert_eq!(state.active_phase(timing, 453), None);
    assert!(!state.credit(&phases, timing, 0, "west", 454));
    assert!(state.credit(&phases, timing, 1, "final", 454));
    assert_eq!(state.status(timing, 454), Status::Won);
    assert_eq!(state.journal(timing, 454, None), Journal::Ineligible);
    assert_eq!(state.journal(timing, 454, Some(false)), Journal::Eligible);
    assert_eq!(state.journal(timing, 454, Some(true)), Journal::Claimed);
    assert_eq!(state.journal(timing, 2000, Some(false)), Journal::Closed);
    assert!(state.bonus_active(timing, 1999));
    assert!(!state.bonus_active(timing, 2000));
    assert_eq!(Progress::default().status(timing, 1000), Status::Failed);
}

#[test]
fn seasonal_shared_phase_can_wait_for_the_next_save() {
    let phases = [
        Phase {
            bosses: vec!["first".into(), "second".into()],
            window_ms: None,
            delay_ms: 8,
            next_save: true,
        },
        Phase {
            bosses: vec!["last".into()],
            window_ms: None,
            delay_ms: 0,
            next_save: false,
        },
    ];
    let timing = Timing {
        opens_at: 100,
        closes_at: 1000,
        bonus_until: 2000,
        next_save_at: 900,
    };
    let mut state = Progress::default();
    assert!(!state.credit(&phases, timing, 0, "first", 99));
    assert!(state.credit(&phases, timing, 0, "first", 110));
    let before_save = Timing {
        next_save_at: 105,
        ..timing
    };
    assert!(state.credit(&phases, before_save, 0, "second", 100));
    assert!(!state.credit(&phases, timing, 1, "last", 907));
    assert_eq!(state.active_phase(timing, 908), Some(1));
    assert!(!state.credit(&phases, timing, 1, "last", 1000));
    assert_eq!(state.status(timing, 1000), Status::Failed);
    assert!(!state.bonus_active(timing, 1000));
}

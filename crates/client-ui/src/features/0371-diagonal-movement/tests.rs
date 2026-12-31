use super::*;
use oteryn_input_actions::{KeyCode, Modifier};
#[test]
fn negotiated_profile_exposes_only_native_keypad_diagonals() -> Result<(), String> {
    for (code, direction) in [
        (95, StepDir::NorthWest),
        (97, StepDir::NorthEast),
        (89, StepDir::SouthWest),
        (91, StepDir::SouthEast),
    ] {
        let event = NormalizedInputEvent::Key {
            code: KeyCode::new(code).map_err(|error| format!("{error:?}"))?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        };
        assert_eq!(keypad_step(std::slice::from_ref(&event), false), None);
        assert_eq!(
            keypad_step(std::slice::from_ref(&event), true),
            Some(direction)
        );
    }
    assert_eq!(keypad_step(&[], true), None);
    let release = NormalizedInputEvent::Key {
        code: KeyCode::new(95).map_err(|error| format!("{error:?}"))?,
        state: ButtonState::Released,
        modifiers: Modifiers::NONE,
        repeat: false,
    };
    assert_eq!(keypad_step(&[release], true), None);
    Ok(())
}

#[test]
fn m40_keypad_diagonals_require_selected_capability() -> Result<(), Box<dyn std::error::Error>> {
    for (code, direction, expected_facing) in [
        (95, StepDir::NorthWest, 3),
        (97, StepDir::NorthEast, 1),
        (89, StepDir::SouthWest, 3),
        (91, StepDir::SouthEast, 1),
    ] {
        let event = NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        };
        assert_eq!(step(std::slice::from_ref(&event), false), None);
        assert_eq!(step(&[event], true), Some(direction));
        assert_eq!(facing(direction), expected_facing);
        let released = NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state: ButtonState::Released,
            modifiers: Modifiers::NONE,
            repeat: false,
        };
        assert_eq!(step(&[released], true), None);
    }
    Ok(())
}

fn arrow(code: KeyCode, state: ButtonState) -> NormalizedInputEvent {
    NormalizedInputEvent::Key {
        code,
        state,
        modifiers: Modifiers::NONE,
        repeat: false,
    }
}

fn down(chord: &mut ArrowChord, code: KeyCode, now: Instant) {
    let event = arrow(code, ButtonState::Pressed);
    chord.observe(std::slice::from_ref(&event));
    assert!(chord.press(&event, now));
}

#[test]
fn two_perpendicular_arrows_held_walk_diagonally_only_with_smart_walking() {
    let now = Instant::now();
    let mut chord = ArrowChord::default();
    down(&mut chord, KeyCode::ARROW_UP, now);
    assert_eq!(chord.direction(true, true), Some(StepDir::North));
    down(&mut chord, KeyCode::ARROW_LEFT, now);
    assert_eq!(chord.direction(true, true), Some(StepDir::NorthWest));
    // Without the option, or without diagonal movement, the newest key wins.
    assert_eq!(chord.direction(false, true), Some(StepDir::West));
    assert_eq!(chord.direction(true, false), Some(StepDir::West));
    // An OS repeat of the older key does not make it the newest.
    let repeat = NormalizedInputEvent::Key {
        code: KeyCode::ARROW_UP,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: true,
    };
    chord.observe(std::slice::from_ref(&repeat));
    assert!(!chord.press(&repeat, now));
    assert_eq!(chord.direction(false, true), Some(StepDir::West));
    // Releasing the newest key falls back to the older one.
    chord.observe(&[arrow(KeyCode::ARROW_LEFT, ButtonState::Released)]);
    assert_eq!(chord.direction(false, true), Some(StepDir::North));
    chord.observe(&[arrow(KeyCode::ARROW_UP, ButtonState::Released)]);
    assert_eq!(chord.direction(false, true), None);
}

#[test]
fn every_perpendicular_pair_maps_to_its_diagonal() {
    for (a, b, expected) in [
        (KeyCode::ARROW_UP, KeyCode::ARROW_RIGHT, StepDir::NorthEast),
        (KeyCode::ARROW_DOWN, KeyCode::ARROW_LEFT, StepDir::SouthWest),
        (
            KeyCode::ARROW_DOWN,
            KeyCode::ARROW_RIGHT,
            StepDir::SouthEast,
        ),
        (KeyCode::ARROW_RIGHT, KeyCode::ARROW_UP, StepDir::NorthEast),
    ] {
        let mut chord = ArrowChord::default();
        down(&mut chord, a, Instant::now());
        down(&mut chord, b, Instant::now());
        assert_eq!(chord.direction(true, true), Some(expected));
    }
}

#[test]
fn opposing_arrows_do_not_cancel_into_a_diagonal() {
    let mut chord = ArrowChord::default();
    down(&mut chord, KeyCode::ARROW_UP, Instant::now());
    down(&mut chord, KeyCode::ARROW_DOWN, Instant::now());
    assert_eq!(chord.direction(true, true), Some(StepDir::South));
}

#[test]
fn focus_capture_and_device_loss_release_held_arrow_chords() {
    for reset in [
        NormalizedInputEvent::FocusChanged { focused: false },
        NormalizedInputEvent::CaptureChanged { captured: false },
        NormalizedInputEvent::DeviceLost,
    ] {
        let mut chord = ArrowChord::default();
        down(&mut chord, KeyCode::ARROW_UP, Instant::now());
        chord.observe(&[reset]);
        assert_eq!(chord.direction(true, true), None);
        down(&mut chord, KeyCode::ARROW_LEFT, Instant::now());
        assert_eq!(chord.direction(true, true), Some(StepDir::West));
    }
}

#[test]
fn a_held_key_repeats_after_two_hundred_milliseconds() {
    let now = Instant::now();
    let mut chord = ArrowChord::default();
    down(&mut chord, KeyCode::ARROW_UP, now);
    assert!(!chord.repeats(now + Duration::from_millis(199)));
    assert!(chord.repeats(now + Duration::from_millis(200)));
}

#[test]
fn a_held_modifier_stops_the_walk_until_its_key_goes_up() -> Result<(), Box<dyn std::error::Error>>
{
    let now = Instant::now();
    let control = Modifiers::one(Modifier::Control);
    let key = |state, modifiers| -> Result<_, oteryn_input_actions::InputError> {
        Ok(NormalizedInputEvent::Key {
            code: KeyCode::new(224)?,
            state,
            modifiers,
            repeat: false,
        })
    };
    let mut chord = ArrowChord::default();
    down(&mut chord, KeyCode::ARROW_UP, now);
    // The platform reports the changed modifiers only after the key itself.
    chord.observe(&[key(ButtonState::Pressed, Modifiers::NONE)?]);
    assert_eq!(chord.direction(false, true), None);
    chord.observe(&[key(ButtonState::Released, control)?]);
    assert_eq!(chord.direction(false, true), Some(StepDir::North));
    Ok(())
}

#[test]
fn overlapping_modifiers_stop_the_walk_until_the_last_one_goes_up()
-> Result<(), Box<dyn std::error::Error>> {
    let control = Modifiers::one(Modifier::Control);
    let both = control.with(Modifier::Shift);
    // Left Ctrl with left Shift, then both Ctrl keys. A release repeats its press's modifiers.
    for (second, held) in [(225, both), (228, control)] {
        let mut chord = ArrowChord::default();
        down(&mut chord, KeyCode::ARROW_UP, Instant::now());
        for (code, state, modifiers, walks) in [
            (224, ButtonState::Pressed, control, false),
            (second, ButtonState::Pressed, held, false),
            (224, ButtonState::Released, control, false),
            (second, ButtonState::Released, held, true),
        ] {
            chord.observe(&[NormalizedInputEvent::Key {
                code: KeyCode::new(code)?,
                state,
                modifiers,
                repeat: false,
            }]);
            assert_eq!(chord.direction(false, true).is_some(), walks);
        }
    }
    Ok(())
}

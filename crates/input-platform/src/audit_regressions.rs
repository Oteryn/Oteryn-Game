//! Complete adapter-to-router streams for the native UI source-audit findings.
use crate::adapter::PlatformButtonState::{Pressed, Released};
use crate::adapter::{PlatformButtonState, PlatformEvent};
use crate::{InputPlatformAdapter, InputPlatformError};
use oteryn_input_actions::{
    ActionEvent, ActionId, ActionPhase, Binding, BindingMap, ContextDefinition, ContextId,
    ContextKind, InputAtom, InputChord, InputError, InputRouter, KeyCode, Modifier, Modifiers,
    NormalizedInputEvent, RepeatPolicy,
};
use std::error::Error;

fn router(modifiers: Modifiers) -> Result<InputRouter, InputError> {
    let context = ContextId::new("audit.gameplay".to_owned())?;
    let map = BindingMap::new(
        vec![ContextDefinition::new(
            context.clone(),
            ContextKind::Gameplay,
            0,
        )],
        vec![Binding::new(
            context.clone(),
            InputChord::new(modifiers, vec![InputAtom::Key(KeyCode::KEY_A)])?,
            ActionId::new("audit.action".to_owned())?,
            RepeatPolicy::Allow,
        )],
        &[],
    )?;
    let mut router = InputRouter::new(map);
    router.set_context_active(&context, true)?;
    Ok(router)
}

fn key(
    adapter: &mut InputPlatformAdapter,
    router: &mut InputRouter,
    code: u16,
    state: PlatformButtonState,
    repeat: bool,
) -> Result<Vec<ActionEvent>, InputPlatformError> {
    let normalized = adapter.process_platform_event(PlatformEvent::Key {
        code: Some(code),
        state,
        repeat,
        text: None,
        synthetic: false,
    })?;
    Ok(normalized
        .iter()
        .flat_map(|event| router.process(event))
        .collect())
}

#[test]
fn complete_control_chord_starts_and_modifier_release_cancels() -> Result<(), Box<dyn Error>> {
    let mut adapter = InputPlatformAdapter::new();
    let mut router = router(Modifiers::one(Modifier::Control))?;
    assert!(key(&mut adapter, &mut router, 224, Pressed, false)?.is_empty());
    let started = key(&mut adapter, &mut router, 4, Pressed, false)?;
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].phase(), ActionPhase::Started);
    assert_eq!(started[0].action().as_str(), "audit.action");
    let cancelled = key(&mut adapter, &mut router, 224, Released, false)?;
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].phase(), ActionPhase::Cancelled);
    assert!(key(&mut adapter, &mut router, 4, Pressed, true)?.is_empty());
    assert!(key(&mut adapter, &mut router, 4, Released, false)?.is_empty());
    assert!(router.held_inputs().is_empty());
    Ok(())
}

#[test]
fn last_shift_side_release_cancels_but_first_side_does_not() -> Result<(), Box<dyn Error>> {
    let mut adapter = InputPlatformAdapter::new();
    let mut router = router(Modifiers::one(Modifier::Shift))?;
    key(&mut adapter, &mut router, 225, Pressed, false)?;
    key(&mut adapter, &mut router, 229, Pressed, false)?;
    let started = key(&mut adapter, &mut router, 4, Pressed, false)?;
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].phase(), ActionPhase::Started);
    assert!(key(&mut adapter, &mut router, 225, Released, false)?.is_empty());
    let repeated = key(&mut adapter, &mut router, 4, Pressed, true)?;
    assert_eq!(repeated.len(), 1);
    assert_eq!(repeated[0].phase(), ActionPhase::Repeated);
    let cancelled = key(&mut adapter, &mut router, 229, Released, false)?;
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].phase(), ActionPhase::Cancelled);
    assert!(key(&mut adapter, &mut router, 4, Pressed, true)?.is_empty());
    Ok(())
}

#[test]
fn unmapped_key_preserves_shift_binding() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), InputPlatformError> {
            let mut adapter = InputPlatformAdapter::new();
            let mut router = router(Modifiers::one(Modifier::Shift))?;
            assert!(key(&mut adapter, &mut router, 225, Pressed, false)?.is_empty());

            // Winit sends an absent code for keys outside its physical mapping.
            for state in [Pressed, Released] {
                let unmapped = adapter.process_platform_event(PlatformEvent::Key {
                    code: None,
                    state,
                    repeat: false,
                    text: None,
                    synthetic: false,
                })?;
                let actions: Vec<_> = unmapped
                    .iter()
                    .flat_map(|event| router.process(event))
                    .collect();
                let started = key(
                    &mut adapter,
                    &mut router,
                    KeyCode::KEY_A.get(),
                    Pressed,
                    false,
                )?;
                assert_eq!(
                    started
                        .iter()
                        .map(|event| (
                            event.action().as_str(),
                            event.context().as_str(),
                            event.phase()
                        ))
                        .collect::<Vec<_>>(),
                    vec![("audit.action", "audit.gameplay", ActionPhase::Started)]
                );
                assert_eq!(unmapped, vec![]);
                assert_eq!(actions, vec![]);
                let ended = key(
                    &mut adapter,
                    &mut router,
                    KeyCode::KEY_A.get(),
                    Released,
                    false,
                )?;
                assert_eq!(ended.len(), 1);
                assert_eq!(ended[0].phase(), ActionPhase::Ended);
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "unmapped key scenario panicked")??;
    Ok(())
}

#[test]
fn modifier_change_does_not_rearm_held_letter() -> Result<(), Box<dyn Error>> {
    let mut adapter = InputPlatformAdapter::new();
    let mut router = router(Modifiers::one(Modifier::Control))?;
    key(&mut adapter, &mut router, 224, Pressed, false)?;
    let first = key(&mut adapter, &mut router, 4, Pressed, false)?;
    assert_eq!(first.len(), 1);
    key(&mut adapter, &mut router, 224, Released, false)?;
    assert!(key(&mut adapter, &mut router, 224, Pressed, false)?.is_empty());
    assert!(key(&mut adapter, &mut router, 4, Pressed, true)?.is_empty());
    key(&mut adapter, &mut router, 4, Released, false)?;
    let fresh = key(&mut adapter, &mut router, 4, Pressed, false)?;
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].phase(), ActionPhase::Started);
    Ok(())
}

#[test]
fn each_modifier_side_preserves_normal_release_and_non_modifier_held_set()
-> Result<(), Box<dyn Error>> {
    for (code, modifier) in [
        (224, Modifier::Control),
        (225, Modifier::Shift),
        (226, Modifier::Alt),
        (227, Modifier::Super),
        (228, Modifier::Control),
        (229, Modifier::Shift),
        (230, Modifier::Alt),
        (231, Modifier::Super),
    ] {
        let mut adapter = InputPlatformAdapter::new();
        let mut router = router(Modifiers::one(modifier))?;
        assert!(key(&mut adapter, &mut router, code, Pressed, false)?.is_empty());
        assert!(router.held_inputs().is_empty());
        let started = key(&mut adapter, &mut router, 4, Pressed, false)?;
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].phase(), ActionPhase::Started);
        assert_eq!(router.held_inputs().len(), 1);
        assert!(
            router
                .held_inputs()
                .contains(&InputAtom::Key(KeyCode::KEY_A))
        );
        let ended = key(&mut adapter, &mut router, 4, Released, false)?;
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].phase(), ActionPhase::Ended);
        assert!(key(&mut adapter, &mut router, code, Released, false)?.is_empty());
        assert!(router.held_inputs().is_empty());
        assert_eq!(router.modifiers(), Modifiers::NONE);
    }
    Ok(())
}

#[test]
fn binding_atoms_reject_all_modifier_positions() -> Result<(), InputError> {
    for code in 224..=231 {
        let modifier = InputAtom::Key(KeyCode::new(code)?);
        for atoms in [
            vec![modifier],
            vec![InputAtom::Key(KeyCode::KEY_A), modifier],
        ] {
            assert_eq!(
                InputChord::new(Modifiers::NONE, atoms),
                Err(InputError::ModifierChordInput)
            );
        }
    }
    Ok(())
}

#[test]
fn modifier_does_not_consume_the_four_atom_chord_limit() -> Result<(), Box<dyn Error>> {
    let context = ContextId::new("audit.four".to_owned())?;
    let atoms = vec![
        InputAtom::Key(KeyCode::KEY_A),
        InputAtom::Key(KeyCode::KEY_B),
        InputAtom::Key(KeyCode::KEY_C),
        InputAtom::Key(KeyCode::KEY_D),
    ];
    let map = BindingMap::new(
        vec![ContextDefinition::new(
            context.clone(),
            ContextKind::Gameplay,
            0,
        )],
        vec![Binding::new(
            context.clone(),
            InputChord::new(Modifiers::one(Modifier::Control), atoms)?,
            ActionId::new("audit.four".to_owned())?,
            RepeatPolicy::Ignore,
        )],
        &[],
    )?;
    let mut router = InputRouter::new(map);
    router.set_context_active(&context, true)?;
    let mut adapter = InputPlatformAdapter::new();
    key(&mut adapter, &mut router, 224, Pressed, false)?;
    for code in 4..7 {
        assert!(key(&mut adapter, &mut router, code, Pressed, false)?.is_empty());
    }
    let started = key(&mut adapter, &mut router, 7, Pressed, false)?;
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].phase(), ActionPhase::Started);
    assert_eq!(router.held_inputs().len(), 4);
    let cancelled = key(&mut adapter, &mut router, 224, Released, false)?;
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].phase(), ActionPhase::Cancelled);
    for code in 4..8 {
        assert!(key(&mut adapter, &mut router, code, Released, false)?.is_empty());
    }
    assert!(router.held_inputs().is_empty());
    Ok(())
}

const INPUT_CHORD: &str = "input-chord crates/input-actions/src/router.rs:239 T4";
const UNMAPPED_KEY: &str = "unmapped-key crates/input-platform/src/adapter.rs:319 T4";
const ALLOWLIST: &str = include_str!("held_input_allowlist.txt");

fn chord_violations() -> Result<bool, Box<dyn Error>> {
    // Exhaust every partition of this key universe into required, held extra
    // and absent keys. Rotate the press order and keep unrelated bindings live.
    let keys = [4, 5, 6, 7, 22, 26, 79, 82];
    let context = ContextId::new("property.global".into())?;
    let action = ActionId::new("property.target".into())?;
    let decoy = ActionId::new("property.decoy".into())?;
    let mut missing = false;
    for required in 1_u32..(1 << keys.len()) {
        if required.count_ones() as usize > oteryn_input_actions::MAX_CHORD_INPUTS {
            continue;
        }
        for held in required..(1 << keys.len()) {
            if held & required != required {
                continue;
            }
            for bits in [0, 1 + (held % 15) as u8] {
                let modifiers = Modifiers::from_bits(bits)?;
                let atoms = keys
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| required & (1 << index) != 0)
                    .map(|(_, code)| KeyCode::new(*code).map(InputAtom::Key))
                    .collect::<Result<Vec<_>, _>>()?;
                let order = (0..keys.len())
                    .cycle()
                    .skip(held as usize % keys.len())
                    .take(keys.len());
                let (before, required_order): (Vec<_>, Vec<_>) = order
                    .filter(|index| held & (1 << index) != 0)
                    .partition(|index| required & (1 << index) == 0);
                let mut bindings = vec![Binding::new(
                    context.clone(),
                    InputChord::new(modifiers, atoms)?,
                    action.clone(),
                    RepeatPolicy::Ignore,
                )];
                // Vary which unrelated single-key bindings are present.
                let decoys = required.wrapping_mul(17) ^ held.rotate_right(3);
                for (index, code) in keys.iter().copied().enumerate() {
                    if required & (1 << index) == 0 && decoys & (1 << index) != 0 {
                        bindings.push(Binding::new(
                            context.clone(),
                            InputChord::new(modifiers, vec![InputAtom::Key(KeyCode::new(code)?)])?,
                            decoy.clone(),
                            RepeatPolicy::Ignore,
                        ));
                    }
                }
                let map = BindingMap::new(
                    vec![ContextDefinition::new(
                        context.clone(),
                        ContextKind::Global,
                        0,
                    )],
                    bindings,
                    &[],
                )?;
                let mut router = InputRouter::new(map);
                let mut events = Vec::new();
                let presses = before.into_iter().chain(required_order);
                let press_count = held.count_ones() as usize;
                for (position, index) in presses.enumerate() {
                    events = router.process(&NormalizedInputEvent::Key {
                        code: KeyCode::new(keys[index])?,
                        state: oteryn_input_actions::ButtonState::Pressed,
                        modifiers,
                        repeat: false,
                    });
                    if position + 1 < press_count {
                        assert!(events.iter().all(|event| event.action() != &action));
                    }
                }
                assert_eq!(router.held_inputs().len(), press_count);
                assert_eq!(router.modifiers(), modifiers);
                if held != required && events.is_empty() {
                    missing = true;
                } else {
                    assert_eq!(events.len(), 1, "held={held:b} required={required:b}");
                    assert_eq!(events[0].action(), &action);
                    assert_eq!(events[0].phase(), ActionPhase::Started);
                }
            }
        }
    }
    Ok(missing)
}

fn movement_violations() -> Result<bool, Box<dyn Error>> {
    // Hold any subset of movement keys, in either binding table shape (with or
    // without live movement bindings), then press an unmodified target key.
    let movement = [
        KeyCode::KEY_W,
        KeyCode::KEY_A,
        KeyCode::KEY_S,
        KeyCode::KEY_D,
        KeyCode::ARROW_UP,
        KeyCode::ARROW_DOWN,
        KeyCode::ARROW_LEFT,
        KeyCode::ARROW_RIGHT,
    ];
    let context = ContextId::new("property.movement".into())?;
    let walk = ActionId::new("property.walk".into())?;
    let target = ActionId::new("property.unmodified".into())?;
    let mut blocked = false;
    for code in [KeyCode::KEY_E, KeyCode::KEY_F, KeyCode::new(58)?] {
        for with_walk in [false, true] {
            let mut bindings = vec![Binding::new(
                context.clone(),
                InputChord::new(Modifiers::NONE, vec![InputAtom::Key(code)])?,
                target.clone(),
                RepeatPolicy::Ignore,
            )];
            if with_walk {
                for key in movement {
                    bindings.push(Binding::new(
                        context.clone(),
                        InputChord::new(Modifiers::NONE, vec![InputAtom::Key(key)])?,
                        walk.clone(),
                        RepeatPolicy::Allow,
                    ));
                }
            }
            let map = BindingMap::new(
                vec![ContextDefinition::new(
                    context.clone(),
                    ContextKind::Gameplay,
                    0,
                )],
                bindings,
                &[],
            )?;
            for held in 1_u32..(1 << movement.len()) {
                let mut router = InputRouter::new(map.clone());
                router.set_context_active(&context, true)?;
                for (index, key) in movement.iter().enumerate() {
                    if held & (1 << index) != 0 {
                        let events = router.process(&NormalizedInputEvent::Key {
                            code: *key,
                            state: oteryn_input_actions::ButtonState::Pressed,
                            modifiers: Modifiers::NONE,
                            repeat: false,
                        });
                        assert!(events.iter().all(|event| event.action() != &target));
                    }
                }
                let events = router.process(&NormalizedInputEvent::Key {
                    code,
                    state: oteryn_input_actions::ButtonState::Pressed,
                    modifiers: Modifiers::NONE,
                    repeat: false,
                });
                let started = events
                    .iter()
                    .filter(|event| {
                        event.action() == &target && event.phase() == ActionPhase::Started
                    })
                    .count();
                assert!(started <= 1, "held={held:b} code={code:?}");
                blocked |= started == 0;
            }
        }
    }
    Ok(blocked)
}

fn unmapped_violations() -> Result<bool, Box<dyn Error>> {
    let mut reset = false;
    for bits in 1..16 {
        let modifiers = Modifiers::from_bits(bits)?;
        for code in [
            None,
            Some(0),
            Some(oteryn_input_actions::MAX_KEY_CODE + 1),
            Some(u16::MAX / 2),
            Some(u16::MAX),
        ] {
            for state in [Pressed, Released] {
                let mut adapter = InputPlatformAdapter::new();
                let mut router = router(modifiers)?;
                adapter.process_platform_event(PlatformEvent::Modifiers { bits })?;
                assert_eq!(key(&mut adapter, &mut router, 4, Pressed, false)?.len(), 1);
                let events = adapter.process_platform_event(PlatformEvent::Key {
                    code,
                    state,
                    repeat: false,
                    text: None,
                    synthetic: false,
                })?;
                let actions: Vec<_> = events
                    .iter()
                    .flat_map(|event| router.process(event))
                    .collect();
                if events == [NormalizedInputEvent::DeviceLost] {
                    assert_eq!(actions.len(), 1);
                    assert_eq!(actions[0].phase(), ActionPhase::Cancelled);
                    assert_eq!(adapter.modifiers()?, Modifiers::NONE);
                    assert_eq!(router.modifiers(), Modifiers::NONE);
                    assert!(router.held_inputs().is_empty());
                    reset = true;
                } else {
                    assert!(actions.is_empty());
                    assert_eq!(adapter.modifiers()?, modifiers);
                    assert_eq!(router.modifiers(), modifiers);
                    assert_eq!(key(&mut adapter, &mut router, 4, Pressed, true)?.len(), 1);
                }
            }
        }
    }
    Ok(reset)
}

#[test]
fn held_key_subsets_activate_bindings() -> Result<(), Box<dyn Error>> {
    assert!(!chord_violations()? || ALLOWLIST.lines().any(|entry| entry == INPUT_CHORD));
    Ok(())
}

#[test]
fn held_movement_keys_never_block_unmodified_bindings() -> Result<(), Box<dyn Error>> {
    assert!(!movement_violations()? || ALLOWLIST.lines().any(|entry| entry == INPUT_CHORD));
    Ok(())
}

#[test]
fn unmapped_keys_preserve_held_modifiers() -> Result<(), Box<dyn Error>> {
    assert!(!unmapped_violations()? || ALLOWLIST.lines().any(|entry| entry == UNMAPPED_KEY));
    Ok(())
}

#[test]
fn held_input_allowlist_has_only_live_entries() -> Result<(), Box<dyn Error>> {
    let observed: Vec<_> = [
        (INPUT_CHORD, chord_violations()? || movement_violations()?),
        (UNMAPPED_KEY, unmapped_violations()?),
    ]
    .into_iter()
    .filter_map(|(entry, occurs)| occurs.then_some(entry))
    .collect();
    assert_eq!(ALLOWLIST.lines().collect::<Vec<_>>(), observed);
    Ok(())
}

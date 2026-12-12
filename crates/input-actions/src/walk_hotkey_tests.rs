use super::*;
use std::error::Error;

pub(super) fn action(value: &str) -> Result<ActionId, InputError> {
    ActionId::new(value.to_owned())
}

pub(super) fn context(value: &str) -> Result<ContextId, InputError> {
    ContextId::new(value.to_owned())
}

pub(super) fn key_chord(code: KeyCode) -> Result<InputChord, InputError> {
    InputChord::new(Modifiers::NONE, vec![InputAtom::Key(code)])
}

pub(super) fn event_key(
    code: KeyCode,
    state: ButtonState,
    modifiers: Modifiers,
    repeat: bool,
) -> NormalizedInputEvent {
    NormalizedInputEvent::Key {
        code,
        state,
        modifiers,
        repeat,
    }
}

#[test]
fn spell_hotkey_starts_while_walking_and_respects_ctrl() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), InputError> {
            let gameplay = context("gameplay")?;
            let digit = KeyCode::new(30)?;
            let ctrl = Modifiers::one(Modifier::Control);
            let cast = action("spell.cast")?;
            let ctrl_cast = action("spell.ctrl_cast")?;
            let map = BindingMap::new(
                vec![ContextDefinition::new(
                    gameplay.clone(),
                    ContextKind::Gameplay,
                    0,
                )],
                vec![
                    Binding::new(
                        gameplay.clone(),
                        key_chord(digit)?,
                        cast.clone(),
                        RepeatPolicy::Ignore,
                    ),
                    Binding::new(
                        gameplay.clone(),
                        InputChord::new(ctrl, vec![InputAtom::Key(digit)])?,
                        ctrl_cast.clone(),
                        RepeatPolicy::Ignore,
                    ),
                ],
                &[],
            )?;
            let mut router = InputRouter::new(map);
            router.set_context_active(&gameplay, true)?;
            let mut press = |key, modifiers| {
                router.process(&event_key(key, ButtonState::Pressed, modifiers, false))
            };

            let ctrl_key = KeyCode::new(224)?;
            assert!(press(ctrl_key, ctrl).is_empty());
            let events = press(digit, ctrl);
            assert_eq!(
                events.iter().map(ActionEvent::action).collect::<Vec<_>>(),
                vec![&ctrl_cast]
            );
            assert_eq!(events[0].phase(), ActionPhase::Started);
            assert_eq!(events[0].context(), &gameplay);
            router.process(&event_key(digit, ButtonState::Released, ctrl, false));
            router.process(&event_key(
                ctrl_key,
                ButtonState::Released,
                Modifiers::NONE,
                false,
            ));

            for arrows in [
                &[KeyCode::ARROW_UP][..],
                &[
                    KeyCode::ARROW_UP,
                    KeyCode::ARROW_DOWN,
                    KeyCode::ARROW_LEFT,
                    KeyCode::ARROW_RIGHT,
                ],
            ] {
                for &arrow in arrows {
                    assert!(
                        router
                            .process(&event_key(
                                arrow,
                                ButtonState::Pressed,
                                Modifiers::NONE,
                                false
                            ))
                            .is_empty()
                    );
                }
                let events = router.process(&event_key(
                    digit,
                    ButtonState::Pressed,
                    Modifiers::NONE,
                    false,
                ));
                assert_eq!(
                    events.iter().map(ActionEvent::action).collect::<Vec<_>>(),
                    vec![&cast]
                );
                assert_eq!(events[0].phase(), ActionPhase::Started);
                assert_eq!(events[0].context(), &gameplay);
                router.process(&event_key(
                    digit,
                    ButtonState::Released,
                    Modifiers::NONE,
                    false,
                ));
                for &arrow in arrows {
                    router.process(&event_key(
                        arrow,
                        ButtonState::Released,
                        Modifiers::NONE,
                        false,
                    ));
                }
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "spell hotkey scenario panicked")??;
    Ok(())
}

use super::*;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
#[test]
fn cp01_training_shortcut_and_request_gate() -> Result<(), Box<dyn std::error::Error>> {
    let code = KeyCode::new(17)?;
    let modifiers = Modifiers::one(Modifier::Control).with(Modifier::Alt);
    let event = |state, modifiers, repeat| NormalizedInputEvent::Key {
        code,
        state,
        modifiers,
        repeat,
    };
    assert!(open_key(&[event(ButtonState::Pressed, modifiers, false)]));
    assert!(!open_key(&[event(ButtonState::Pressed, modifiers, true)]));
    assert!(!open_key(&[event(ButtonState::Released, modifiers, false)]));
    assert!(!open_key(&[event(
        ButtonState::Pressed,
        modifiers.with(Modifier::Shift),
        false
    )]));
    assert!(!open_key(&[event(
        ButtonState::Pressed,
        Modifiers::NONE,
        false
    )]));
    let mut panel = Panel::default();
    assert!(!request(&mut panel, 1));
    assert!(panel_text(&panel).contains("Unavailable"));
    panel.selected = true;
    assert!(request(&mut panel, 1));
    assert!(!request(&mut panel, 2));
    assert_eq!(panel.pending_kind, 1);
    assert!(panel_text(&panel).contains("Waiting"));
    panel.failed("The session has ended");
    assert!(!panel.pending);
    assert!(panel_text(&panel).contains("ended"));
    Ok(())
}

#[test]
fn gap_0604_training_comparison_requires_the_matching_pending_command() {
    use oteryn_client_runtime::raw_feature::{
        CommandStatus, GatedCommandResult, loop_training::OfflineTrainingSkills,
    };
    let mut panel = Panel {
        selected: true,
        choice_selected: true,
        ..Panel::default()
    };
    let command = compare();
    let other =
        choose(oteryn_client_runtime::raw_feature::loop_training::OfflineTrainingSkill::Sword);
    let skills = OfflineTrainingSkills {
        levels: [14, 15, 16, 17, 18, 19],
        pool_minutes: 720,
    };
    let result = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::DuplicateReplay,
        payload: skills.encode(),
    };
    assert!(request(&mut panel, command.kind));
    assert!(!apply(&mut panel, &other, &result));
    assert!(panel.pending);
    assert_eq!(panel.skills, None);
    assert!(!apply(&mut panel, &command, &result));
    assert!(!panel.pending);
    assert_eq!(panel.skills, Some(skills));
    assert!(!panel.offline_confirmed);
}

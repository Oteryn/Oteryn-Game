use super::*;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
#[test]
fn pc02_player_report_shortcut_and_request_gate() -> Result<(), Box<dyn std::error::Error>> {
    let code = KeyCode::new(21)?;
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
fn pc02_player_report_view_keeps_confirmed_result_during_refusal() {
    let mut panel = Panel {
        selected: true,
        summary: "Confirmed server result".into(),
        ..Default::default()
    };
    let idle = panel_text(&panel);
    assert!(idle.starts_with("Player reports"));
    assert!(idle.contains("Confirmed server result"));
    assert!(request(&mut panel, 1));
    assert!(panel_text(&panel).contains("Waiting"));
    panel.failed("The server refused the request");
    let refused = panel_text(&panel);
    assert!(refused.contains("refused"));
    assert!(refused.contains("Confirmed server result"));
    assert!(!panel.pending);
    let fresh = Panel::default();
    assert!(fresh.fields.iter().all(String::is_empty));
    assert!(fresh.summary.is_empty());
    assert!(panel_text(&fresh).contains("Unavailable"));
}

#[test]
fn gap_0585_conversation_refusal_preserves_the_report_receipt() {
    use oteryn_client_runtime::{
        player_report as wire,
        raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
    };

    let mut panel = Panel {
        selected: true,
        named_selected: true,
        summary: "Report #42 queued".into(),
        ..Panel::default()
    };
    let command = FeatureCommand {
        capability: wire::CAPABILITY_RULE_VIOLATION_V1,
        kind: wire::COMMAND_TYPE_RULE_VIOLATION_CONVERSATION,
        payload: vec![2],
    };
    let mut result = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Rejected,
        payload: wire::CONVERSATION_UNAVAILABLE.as_bytes().to_vec(),
    };
    assert!(request(&mut panel, command.kind));
    apply_result(&mut panel, &command, &result);
    assert_eq!(panel.feedback, wire::CONVERSATION_UNAVAILABLE);
    assert_eq!(panel.summary, "Report #42 queued");
    assert!(!panel.pending);

    assert!(request(&mut panel, command.kind));
    result.payload.clear();
    apply_result(&mut panel, &command, &result);
    assert_eq!(panel.feedback, "The server refused the report");
    assert_eq!(panel.summary, "Report #42 queued");
    assert!(!panel.pending);
}

#[test]
fn the_guide_names_the_key_that_opens_the_bug_report() {
    assert!(panel_text(&Panel::default()).contains("Guided bug report: Ctrl+Z"));
    let mut guide = crate::guide::Guide::default();
    guide.select(crate::guide::Page::Help);
    assert!(guide.text().contains("Bug report: Ctrl+Z "));
}

use oteryn_client_runtime::{
    raw_feature::{CommandStatus, GatedCommandResult},
    server_modal::{COMMAND_TYPE_SERVER_MODAL_ANSWER, QUERY_WITH_TERMINAL_REPLY},
};
use oteryn_client_ui::server_modal::{
    Answer, Panel, TerminalReplies, answer, apply_result, keyboard_button, panel_text, query,
};

// The dialog payload was captured from the served S07 PostgreSQL refusal scenario.
// Keep the bytes independent of the encoder so decoding changes are observable.
const BED_DIALOG: &[u8] = b"\x01\x01\x00\x00\x00\x0e\x00Choose a Skill\x2b\x00Please choose a skill for offline training:\x06\x04\x1a\x00Axe Fighting and Shielding\x02\x1b\x00Club Fighting and Shielding\x05\x1f\x00Distance Fighting and Shielding\x01\x1b\x00Fist Fighting and Shielding\x06\x19\x00Magic Level and Shielding\x03\x1c\x00Sword Fighting and Shielding\x02\x01\x04\x00Okay\x02\x06\x00Cancel\x01\x02\x00";
const MAGIC_ANSWER: &[u8] = &[1, 0, 0, 0, 1, 1, 6];
const SLEEP_ACK: &[u8] = &[3, 1, 0, 0, 0, 1, 1, 6];

#[test]
fn bed_skill_dialog_shows_training_choices_and_closes_once_on_sleep_ack()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let request = query(&mut panel).ok_or("bed modal query")?;
    assert_eq!(request.payload, QUERY_WITH_TERMINAL_REPLY);

    assert!(apply_result(&mut panel, &accepted(1, BED_DIALOG)));
    assert_eq!(panel.terminal_replies, TerminalReplies::Enabled);
    assert!(panel_text(&panel).starts_with("Choose a Skill\r\n"));
    let displayed = panel.active.as_ref().ok_or("displayed bed dialog")?;
    assert_eq!(
        displayed
            .choices
            .iter()
            .map(|(id, label)| (*id, label.as_str()))
            .collect::<Vec<_>>(),
        [
            (4, "Axe Fighting and Shielding"),
            (2, "Club Fighting and Shielding"),
            (5, "Distance Fighting and Shielding"),
            (1, "Fist Fighting and Shielding"),
            (6, "Magic Level and Shielding"),
            (3, "Sword Fighting and Shielding"),
        ]
    );
    assert_eq!(keyboard_button(&panel, false), None);
    assert_eq!(keyboard_button(&panel, true), Some(2));
    assert_eq!(
        displayed.buttons,
        [(1, String::from("Okay")), (2, String::from("Cancel"))]
    );
    let choice = Answer {
        dialog_id: displayed.id,
        button_id: 1,
        choice_id: Some(6),
    };
    let request = answer(&mut panel, choice).ok_or("bed skill answer")?;
    assert_eq!(request.kind, COMMAND_TYPE_SERVER_MODAL_ANSWER);
    assert_eq!(request.payload, MAGIC_ANSWER);
    assert!(!panel.logged_out);

    assert!(apply_result(&mut panel, &accepted(2, SLEEP_ACK)));
    assert!(panel.logged_out);
    assert!(panel.active.is_none());
    let ended = panel.clone();
    let replay = GatedCommandResult {
        status: CommandStatus::DuplicateReplay,
        ..accepted(2, SLEEP_ACK)
    };
    assert!(!apply_result(&mut panel, &replay));
    assert_eq!(panel, ended);
    assert!(query(&mut panel).is_none());
    Ok(())
}

fn accepted(command_id: u64, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id,
        server_sequence: command_id,
        status: CommandStatus::Accepted,
        payload: payload.to_vec(),
    }
}

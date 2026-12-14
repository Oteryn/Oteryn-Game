use crate::{combat_input::PlayCommand, play::play_channel};
use oteryn_session::{CommandStatus, GatedCommandResult, tutorial_vocation as wire};

#[test]
fn tutorial_vocation_background_refusal_has_feedback_in_play()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.tutorial_vocation_initialize(true);
    link.tutorial_vocation_request(None);
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected vocation poll".into());
    };
    assert_eq!(command.capability, wire::CAPABILITY_TUTORIAL_VOCATION_V1);
    assert_eq!(command.kind, wire::COMMAND_TYPE_TUTORIAL_VOCATION);
    assert!(command.payload.is_empty());
    outbox.tutorial_vocation_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Rejected,
        payload: Vec::new(),
    });
    let panel = link.tutorial_vocation_panel();
    assert!(!panel.pending);
    assert_eq!(
        panel.feedback,
        Some("The server refused the vocation offer request.")
    );
    Ok(())
}

use crate::play::play_channel;

#[test]
#[ignore = "requires a fresh live I17c receipt capture"]
fn replays_i17c_native_hotkeys_from_live_capture() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    use oteryn_session::{CommandStatus, ItemMoveOutcome};

    #[derive(serde::Deserialize)]
    struct Receipt {
        definition: u32,
        tiered: bool,
        request: Vec<u8>,
        command_id: u64,
        server_sequence: u64,
        status: u32,
        response: Vec<u8>,
        outcome: String,
    }

    let path = std::env::var_os("OTERYN_I17C_CAPTURE").ok_or("missing live I17c capture")?;
    let receipts: Vec<Receipt> = serde_json::from_slice(&std::fs::read(path)?)?;
    assert_eq!(receipts.len(), 10);
    let (link, mut commands, outbox) = play_channel();
    outbox.hotkey_equip_initialize(true);
    let mut previous = (0, 0);
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(58)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    };
    for receipt in receipts {
        assert!(receipt.command_id > previous.0 && receipt.server_sequence > previous.1);
        previous = (receipt.command_id, receipt.server_sequence);
        assert_eq!(receipt.status, CommandStatus::Accepted as u32);
        outbox.hotkey_equip_tiered(receipt.tiered);
        outbox.hotkey_equip_items(vec![receipt.definition]);
        assert!(link.hotkey_equip_assign(0, receipt.definition));
        let wrong_key = NormalizedInputEvent::Key {
            code: KeyCode::new(59)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        };
        assert!(!link.hotkey_equip_input(&[wrong_key]));
        assert!(commands.try_recv().is_err());
        assert!(link.hotkey_equip_input(std::slice::from_ref(&event)));
        let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
            return Err("native key did not dispatch a mechanic command".into());
        };
        assert_eq!((command.capability, command.command_type), (179, 348));
        assert_eq!(command.payload, receipt.request);
        assert!(link.hotkey_equip_panel().pending);
        assert!(link.hotkey_equip_input(std::slice::from_ref(&event)));
        assert!(commands.try_recv().is_err());
        outbox.hotkey_equip_result(
            &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
                command_id: receipt.command_id,
                status: CommandStatus::Accepted,
                server_sequence: receipt.server_sequence,
                payload: receipt.response,
            },
        );
        let expected = match receipt.outcome.as_str() {
            "Moved" => ItemMoveOutcome::Moved,
            "SlotMismatch" => ItemMoveOutcome::SlotMismatch,
            "NoRoom" => ItemMoveOutcome::NoRoom,
            _ => return Err("unknown expected outcome".into()),
        };
        let panel = link.hotkey_equip_panel();
        assert_eq!(panel.outcome, Some(expected));
        assert!(!panel.pending && panel.feedback.is_none());
    }
    Ok(())
}

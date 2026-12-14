use super::*;

#[test]
fn item_hotkey_form_displays_success_and_refusals() -> TestResult {
    use oteryn_client_runtime::cui3::refusal_detail::{
        CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, append_refusal_detail,
    };

    let (mut app, mut commands, outbox) = capable()?;
    press(&mut app, 8, ctrl_shift())?;
    drain(&mut commands);
    let mut refused = vec![8, 9];
    append_refusal_detail(
        &mut refused,
        &[CAPABILITY_REFUSAL_DETAIL_V1],
        Some(RefusalDetail::NotPossible),
    );
    for (index, (status, payload, message)) in [
        (CommandStatus::Accepted, vec![8, 1], "Equipment updated"),
        (
            CommandStatus::Accepted,
            vec![8, 5],
            "There is not enough room",
        ),
        (
            CommandStatus::DuplicateReplay,
            refused,
            "Sorry, not possible.",
        ),
        (
            CommandStatus::Rejected,
            Vec::new(),
            "The server refused the equip action",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            Vec::new(),
            "The equip result expired. Check your equipment.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        set(&mut app, 2, "3031");
        click(&mut app, Some(4))?;
        let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
            return Err("equip definition command".into());
        };
        assert_eq!((command.capability, command.command_type), (179, 348));
        assert_eq!(command.payload, 3031_u32.to_be_bytes());
        let command_id = index as u64 + 1;
        outbox.bevy_hotkey_equip_result(&GatedCommandResult {
            command_id,
            server_sequence: command_id,
            status,
            payload,
        });
        assert!(summary(&mut app).contains(message), "{status:?}: {message}");
    }
    Ok(())
}

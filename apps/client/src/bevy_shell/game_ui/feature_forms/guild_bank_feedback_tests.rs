use super::*;

#[test]
fn guild_bank_form_projects_refusal_classes() -> TestResult {
    use oteryn_session::property_services::guild_bank as wire;

    let (mut app, mut commands, outbox) = capable()?;
    outbox.bevy_guild_bank_selected();
    open_key(
        &mut app,
        crate::play::PlayLink::guild_bank_input,
        5,
        ctrl().with(Modifier::Alt),
    )?;
    assert!(form_open(&app, "Guild bank")?);
    app.update();
    // The row of the answer keeps its height before, during and after a question.
    let row = (app.world_mut().query::<(&services::Line, &Node)>())
        .iter(app.world())
        .find_map(|(line, node)| (line.0 == 2).then_some(node.min_height));
    assert_eq!(row, Some(px(14.)));
    for (code, button, action, expected) in [
        (
            2,
            2,
            wire::GuildBankAction::Withdraw(100),
            "Guild bank access denied",
        ),
        (
            3,
            1,
            wire::GuildBankAction::Deposit(100),
            "Guild is disbanding",
        ),
        (
            4,
            1,
            wire::GuildBankAction::Deposit(100),
            "Insufficient personal bank balance",
        ),
        (
            4,
            2,
            wire::GuildBankAction::Withdraw(100),
            "Insufficient guild bank balance",
        ),
        (
            5,
            1,
            wire::GuildBankAction::Deposit(100),
            "Guild bank balance limit reached",
        ),
        (
            5,
            2,
            wire::GuildBankAction::Withdraw(100),
            "Personal bank balance limit reached",
        ),
        (
            5,
            4,
            wire::GuildBankAction::Claim,
            "Personal bank balance limit reached",
        ),
        (
            6,
            1,
            wire::GuildBankAction::Deposit(100),
            "Junior characters cannot transact",
        ),
        (7, 4, wire::GuildBankAction::Claim, "No open claim"),
    ] {
        set(&mut app, 0, "01010101010171018101010101010101");
        set(&mut app, 1, "100");
        click(&mut app, Some(button))?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected a guild bank command".into());
        };
        assert_eq!(command.capability, wire::CAPABILITY_GUILD_BANK_V1);
        assert_eq!(command.kind, wire::COMMAND_TYPE_GUILD_BANK_INTENT);
        let sent = wire::decode_guild_bank_intent(&command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(sent.action, action);
        let payload = wire::encode_guild_bank_reply(&wire::GuildBankReply {
            code,
            bank_balance: 0,
            guild_balance: 0,
            claim: 0,
            entries: vec![],
            next: None,
            claims: vec![],
            next_claim: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        outbox.bevy_properties_result(&command, &accepted(payload));
        assert_eq!(summary(&mut app), expected);
    }

    for (status, expected) in [
        (
            CommandStatus::Rejected,
            "The server refused the guild bank request",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            "The server no longer has the result of this guild bank request. Refresh to check its outcome.",
        ),
    ] {
        click(&mut app, Some(0))?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected a guild bank query".into());
        };
        assert_eq!(command.kind, wire::COMMAND_TYPE_GUILD_BANK_QUERY);
        outbox.bevy_properties_result(
            &command,
            &GatedCommandResult {
                status,
                ..accepted(vec![])
            },
        );
        assert_eq!(summary(&mut app), expected);
    }
    Ok(())
}

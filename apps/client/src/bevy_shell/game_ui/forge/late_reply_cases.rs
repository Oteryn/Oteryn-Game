//! A late paid reply rereads the items; an unresolved retry leaves the tabs usable.
use super::*;
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};

fn attempt(operation: Operation) -> Request {
    let pair = operation.requires_pair();
    let mut occurrence = [1; 16];
    occurrence[6] = 0x70;
    occurrence[8] = 0x80;
    Request {
        operation,
        occurrence,
        first_item: std::num::NonZeroU64::new(2).filter(|_| pair),
        second_item: std::num::NonZeroU64::new(3).filter(|_| pair),
        boost: false,
        protect: false,
        history_limit: 0,
    }
}

#[test]
fn a_late_conversion_reply_after_a_timeout_reads_the_items_again() -> Result<(), Error> {
    let paid = attempt(Operation::DustToSlivers);
    let mut p = panel()?;
    p.open = true;
    p.pending = true;
    p.submitted = Some(paid);
    p.retry = Some(paid);
    p.preview.items.clear();
    let (mut app, mut commands, outbox) = fixture(p)?;
    while commands.try_recv().is_ok() {}
    outbox.bevy_forge_test_result(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: br#"{"operation":"dust_to_slivers","succeeded":true,"applied":true,"bonus":0,"result":null}"#
            .to_vec(),
    });
    app.update();
    let PlayCommand::Feature(c) = commands.try_recv()? else {
        return Err("item read".into());
    };
    assert!(matches!(
        wire::Request::decode(&c.payload).map(|r| r.selection),
        Some(wire::Selection::Browse { after: 0 })
    ));
    Ok(())
}

#[test]
fn an_unresolved_retry_still_allows_switching_tabs() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    p.retry = Some(attempt(Operation::Fusion));
    let (mut app, _commands, _) = fixture(p)?;
    for tab in [Tab::Transfer, Tab::Fusion, Tab::History] {
        open(&mut app, tab)?;
        assert_eq!(app.world().resource::<State>().tab, tab);
    }
    Ok(())
}

#[test]
fn a_tab_switched_during_an_attempt_takes_the_operation_after_its_answer() -> Result<(), Error> {
    for (operation, other, wanted) in [
        (Operation::Fusion, Tab::Transfer, Operation::Transfer),
        (Operation::Transfer, Tab::Fusion, Operation::Fusion),
    ] {
        let mut p = panel()?;
        p.open = true;
        p.operation = operation;
        p.preview.quote = None;
        p.pending = true;
        let (mut app, _commands, outbox) = fixture(p)?;
        open(&mut app, other)?;
        assert_eq!(app.world().resource::<State>().tab, other);
        assert_eq!(current(&app)?.operation, operation);
        let mut answered = current(&app)?;
        answered.pending = false;
        outbox.bevy_forge_test_panel(answered);
        app.update();
        assert_eq!(current(&app)?.operation, wanted);
        assert_eq!(app.world().resource::<State>().tab, other);
    }
    Ok(())
}

#[test]
fn history_opened_during_an_item_read_is_queried_after_it() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    p.preview.pending = Some(wire::Request {
        nonce: p.preview.nonce,
        selection: wire::Selection::Browse { after: 0 },
    });
    let (mut app, mut commands, outbox) = fixture(p)?;
    while commands.try_recv().is_ok() {}
    open(&mut app, Tab::History)?;
    assert!(commands.try_recv().is_err());
    let mut answered = current(&app)?;
    answered.preview.pending = None;
    outbox.bevy_forge_test_panel(answered);
    app.update();
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(c)
            if Request::decode(&c.payload).is_some_and(|r| r.operation == Operation::QueryHistory)
    ));
    Ok(())
}

#[test]
fn lane03_forge_effects_button_queries_selected_receiver() -> Result<(), Error> {
    use oteryn_session::CommandStatus;
    for (status, payload, expected) in [
        (
            CommandStatus::Accepted,
            wire::Payload::Effects(wire::Effects {
                item: item(2, 1)?,
                tiers: ["0", "1 (0.50% Onslaught)"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain((2..=10).map(|tier| tier.to_string()))
                    .collect(),
            }),
            "Tier 1 (0.50% Onslaught)",
        ),
        (
            CommandStatus::Rejected,
            wire::Payload::Refused,
            "Forge preview refused; refresh current items",
        ),
    ] {
        let (mut app, mut commands, outbox) = fixture(Panel {
            open: true,
            ..panel()?
        })?;
        // The picture of the chosen item.
        click(&mut app, Kind::Effects)?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected Forge preview command".into());
        };
        let request = wire::Request::decode(&command.payload).ok_or("preview request")?;
        assert_eq!(
            request.selection,
            wire::Selection::Effects(std::num::NonZeroU64::new(2).ok_or("handle")?)
        );
        outbox.bevy_forge_test_preview_result(
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                status,
                server_sequence: 1,
                payload: wire::Reply {
                    nonce: request.nonce,
                    payload,
                }
                .encode()
                .ok_or("effects reply")?,
            },
        );
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0.contains(expected)),
            "expected visible Forge result {expected:?}"
        );
    }
    Ok(())
}

/// A character without a backpack: the item list is refused, but the dust limit can be raised.
#[test]
fn a_refused_item_list_still_sells_the_dust_limit() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    (p.first_item, p.second_item) = (0, 0);
    p.preview.items.clear();
    p.preview.quote = None;
    p.preview.refresh = true;
    let (mut app, mut commands, outbox) = fixture(p)?;
    let PlayCommand::Feature(browse) = commands.try_recv()? else {
        return Err("item read".into());
    };
    outbox.bevy_forge_test_preview_result(
        &browse,
        &oteryn_client_runtime::raw_feature::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: Vec::new(),
        },
    );
    app.update();
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(c)
            if c.command_type == oteryn_client_runtime::cui3::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY
    ));
    outbox.bevy_forge_test_result(&ServerMechanicResponse {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: br#"{"current_dust":100,"dust_limit":100}"#.to_vec(),
    });
    app.update();
    open(&mut app, Tab::Conversion)?;
    click(&mut app, Kind::Convert(Operation::DustLimit))?;
    let PlayCommand::ServerMechanic(raise) = commands.try_recv()? else {
        return Err("the raise".into());
    };
    assert_eq!(
        Request::decode(&raise.payload).ok_or("request")?.operation,
        Operation::DustLimit
    );
    Ok(())
}

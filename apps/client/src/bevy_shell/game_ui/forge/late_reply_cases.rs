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

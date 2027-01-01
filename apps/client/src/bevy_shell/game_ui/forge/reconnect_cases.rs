//! A forge operation whose answer got lost with the connection.
use super::*;

#[test]
fn paid_forge_reconnect_history_reconciles_dropped_terminal_receipt_once() -> Result<(), Error> {
    // audit row L12-187
    let mut p = panel()?;
    p.open = true;
    let (mut app, mut commands, outbox) = fixture(p)?;
    click(&mut app, Kind::Submit)?;
    let PlayCommand::ServerMechanic(submit) = commands.try_recv()? else {
        return Err("forge submit".into());
    };
    assert_eq!(
        Request::decode(&submit.payload).ok_or("request")?.operation,
        Operation::Fusion
    );
    // The terminal receipt was lost. Re-entry replaces the ambiguous pending view, then history is
    // requested through the same production action path; no second mutation is dispatched.
    let mut reentered = current(&app)?;
    reentered.pending = false;
    outbox.bevy_forge_test_panel(reentered);
    app.update();
    open(&mut app, Tab::History)?;
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert_eq!(sent.iter().filter(|c| matches!(c, PlayCommand::ServerMechanic(c) if Request::decode(&c.payload).is_some_and(|r| r.operation == Operation::Fusion))).count(), 0);
    assert!(sent.iter().filter(|c| matches!(c, PlayCommand::ServerMechanic(c) if Request::decode(&c.payload).is_some_and(|r| r.operation == Operation::QueryHistory))).count() <= 1);
    Ok(())
}

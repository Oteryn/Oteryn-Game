use crate::play::play_channel;

#[test]
fn stash_opened_during_admission_sends_first_read() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.begin_exchange_admission();
    outbox.stash_initialize(true);
    link.open_stash();
    assert!(link.stash_panel().open);
    assert!(commands.try_recv().is_err());
    outbox.scope_initialized();
    let marker = commands
        .try_recv()
        .map_err(|_| "stash first read was lost")?;
    assert!(outbox.take_fifo_feature(marker).is_some());
    Ok(())
}

#[test]
fn spellbook_opened_during_admission_sends_first_read() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.begin_exchange_admission();
    outbox.spellbook_details_initialize(true);
    assert!(link.spellbook_open());
    assert!(commands.try_recv().is_err());
    outbox.scope_initialized();
    let marker = commands
        .try_recv()
        .map_err(|_| "spellbook first read was lost")?;
    let query = outbox
        .fixture_feature_command(marker)
        .ok_or("spellbook read")?;
    assert_eq!(query.capability, 449);
    Ok(())
}

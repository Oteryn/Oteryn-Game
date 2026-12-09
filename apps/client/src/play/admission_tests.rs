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

#[test]
fn rem01c_spellbook_open_before_selection_requests_the_detailed_page()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.begin_exchange_admission();
    link.spell_catalog_open();
    outbox.spellbook_details_initialize(true);
    outbox.scope_initialized();

    let marker = commands
        .try_recv()
        .map_err(|_| "no detailed spellbook read")?;
    let query = outbox
        .fixture_feature_command(marker)
        .ok_or("spellbook read")?;
    assert_eq!(query.capability, 449);
    Ok(())
}

#[test]
fn rem01c_stash_then_vip_keep_input_order_during_initialization()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut commands, outbox) = play_channel();
    outbox.begin_exchange_admission();
    outbox.stash_initialize(true);
    outbox.vip_initialize(true);
    let ctrl = |code| NormalizedInputEvent::Key {
        code,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    assert!(link.stash_input(&[ctrl(KeyCode::KEY_S)]));
    assert!(link.vip_input(&[ctrl(KeyCode::new(25)?)]));
    outbox.scope_initialized();

    let marker = commands.try_recv()?;
    assert_eq!(
        outbox
            .fixture_feature_command(marker)
            .map(|command| command.capability),
        Some(62)
    );
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Vip(_)
    ));
    Ok(())
}

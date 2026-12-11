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

#[test]
fn s6fu1_cyclopedia_and_stash_keep_first_open_order() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::cyclopedia_character::Intent;
    use oteryn_session::cyclopedia_character::CharacterTab;
    for stash_first in [true, false] {
        let (link, mut commands, outbox) = play_channel();
        outbox.begin_exchange_admission();
        outbox.stash_initialize(true);
        outbox.cyclopedia_character_initialize(true);
        crate::play::mailbox::lock(&link.mailbox)
            .cyclopedia_character
            .open = true;
        if stash_first {
            link.open_stash();
        }
        assert!(link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::Offence)));
        if !stash_first {
            link.open_stash();
        }
        assert!(commands.try_recv().is_err());
        outbox.scope_initialized();

        let mut capabilities = Vec::new();
        while let Ok(command) = commands.try_recv() {
            capabilities.push(match command {
                PlayCommand::Feature(command) => command.capability,
                marker => {
                    outbox
                        .fixture_feature_command(marker)
                        .ok_or("first-open read")?
                        .capability
                }
            });
        }
        let expected = if stash_first { [62, 199] } else { [199, 62] };
        assert_eq!(capabilities, expected);
    }
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub(crate) fn finish_test_panel_admission(&self) {
        use crate::play::mailbox::lock;
        {
            let mut mailbox = lock(&self.0);
            mailbox.discovery.history.selected = true;
            mailbox.discovery.inspection.selected = true;
            mailbox.market.selected = true;
            mailbox.quest.state.selected = true;
        }
        self.vip_initialize(true);
        self.scope_initialized();
    }
}

#[test]
fn cyclopedia_reads_queued_during_admission_block_later_stash()
-> Result<(), Box<dyn std::error::Error>> {
    ordered_cyclopedia_reads_before_stash(false)
}

#[test]
fn inbox_opened_during_admission_keeps_its_place_before_stash()
-> Result<(), Box<dyn std::error::Error>> {
    ordered_cyclopedia_reads_before_stash(true)
}

fn ordered_cyclopedia_reads_before_stash(inbox: bool) -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::cyclopedia_character::Intent;
    use oteryn_session::cyclopedia_character::CharacterTab;

    let (link, mut commands, outbox) = play_channel();
    outbox.begin_exchange_admission();
    outbox.stash_initialize(true);
    outbox.cyclopedia_character_initialize(true);
    crate::play::mailbox::lock(&link.mailbox)
        .cyclopedia_character
        .open = true;
    assert!(link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::Offence)));
    if inbox {
        link.store_inbox_set_open(true);
    } else {
        assert!(link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::Achievements)));
    }
    link.open_stash();
    outbox.scope_initialized();

    let PlayCommand::Feature(offence) = commands.try_recv()? else {
        return Err("expected the first Cyclopedia read".into());
    };
    assert_eq!(offence.capability, 199);
    assert!(
        commands.try_recv().is_err(),
        "Stash overtook the queued Cyclopedia read"
    );
    let active = outbox
        .start_cyclopedia_exchange(&offence)
        .ok_or("active Offence read")?;
    outbox.cyclopedia_reply(
        active,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: vec![],
        },
    );

    let second = commands.try_recv()?;
    let read = match second {
        PlayCommand::Feature(read) if inbox => read,
        marker if !inbox => outbox
            .fixture_feature_command(marker)
            .ok_or("Achievements read")?,
        _ => return Err("expected the Inbox read".into()),
    };
    assert_eq!(read.capability, 199);
    assert_eq!(
        read.payload,
        if inbox {
            oteryn_client_runtime::cyclopedia_character::items::request(0)
        } else {
            oteryn_client_runtime::cyclopedia_character::achievements::AchievementRequest {
                page: 0,
                target: None,
            }
            .encode()
            .to_vec()
        }
    );
    let stash = outbox
        .fixture_feature_command(commands.try_recv()?)
        .ok_or("Stash read")?;
    assert_eq!(stash.capability, 62);
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn cyclopedia_hotkey_registers_its_read_before_stash_without_a_frame()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

    let (link, mut commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.begin_exchange_admission();
    outbox.stash_initialize(true);
    outbox.cyclopedia_character_initialize(true);
    assert!(
        link.cyclopedia_character_input(&[NormalizedInputEvent::Key {
            code: KeyCode::new(24)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control),
            repeat: false,
        }])
    );
    link.open_stash();
    outbox.scope_initialized();

    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(read) if read.capability == 199));
    let stash = outbox
        .fixture_feature_command(commands.try_recv()?)
        .ok_or("Stash read")?;
    assert_eq!(stash.capability, 62);
    Ok(())
}

use super::*;

#[test]
fn cooldown_tracker_resolves_catalogue_names_in_native_rows() -> TestResult {
    use oteryn_client_runtime::boss_encounter as wire;
    let (mut app, outbox) = app()?;
    load_boss_name(&mut app, &outbox)?;
    select(&mut app, Tool::Bosses)?;
    click_caption(&mut app, "Refresh cooldowns")?;
    let cmd = boss_command(&mut app, 133)?;
    assert_eq!(cmd.payload, [16, 1]);
    publish_boss_result(
        &outbox,
        3,
        wire::encode_cooldown_list(
            100,
            &[
                wire::BossCooldownEntry {
                    boss_key: "oteryn:boss.known".into(),
                    available_at_unix_ms: 100,
                },
                wire::BossCooldownEntry {
                    boss_key: "oteryn:boss.unknown_champion".into(),
                    available_at_unix_ms: 100,
                },
            ],
            false,
        )
        .map_err(|error| format!("{error:?}"))?,
    );
    app.update();
    let text = report(&mut app)?;
    assert!(text.contains("Catalogue Champion: Ready"));
    assert!(text.contains("Unknown Champion: Ready"));
    click_caption(&mut app, "Bosstiary: Catalogue Champion")?;
    let cmd = boss_command(&mut app, 133)?;
    let query = wire::catalogue::Query::decode(&cmd.payload).ok_or("catalogue query")?;
    assert_eq!(query.search, "Catalogue Champion");
    Ok(())
}

#[test]
fn reward_refresh_shows_catalogue_name_and_death_id() -> TestResult {
    use oteryn_client_runtime::boss_encounter as wire;
    let (mut app, outbox) = app()?;
    load_boss_name(&mut app, &outbox)?;
    select(&mut app, Tool::Bosses)?;
    let boss_panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .boss_encounter_panel();
    if boss_panel.pending {
        boss_command(&mut app, 133)?;
        publish_boss_result(
            &outbox,
            3,
            wire::encode_cooldown_list(100, &[], false).map_err(|error| format!("{error:?}"))?,
        );
        app.update();
    }
    click_caption(&mut app, "Refresh rewards")?;
    assert!(boss_command(&mut app, 340)?.payload.is_empty());
    let mut death = [7; 16];
    death[6] = 0x70;
    death[8] = 0x80;
    publish_boss_result(
        &outbox,
        4,
        wire::encode_reward_chest(
            100,
            &[wire::BossRewardChestEntry {
                death,
                boss_key: "oteryn:boss.known".into(),
                minted_at_unix_ms: 100,
                expires_at_unix_ms: 100 + wire::BOSS_REWARD_EXPIRY_MS,
                item_count: 2,
            }],
        )
        .map_err(|error| format!("{error:?}"))?,
    );
    app.update();
    assert!(
        report(&mut app)?
            .contains("Catalogue Champion | 2 items | death 07070707070770078007070707070707")
    );
    click_caption(&mut app, "Refresh rewards")?;
    assert!(boss_command(&mut app, 340)?.payload.is_empty());
    outbox.bevy_bosstiary_result(&oteryn_session::GatedCommandResult {
        command_id: 5,
        server_sequence: 5,
        status: oteryn_session::CommandStatus::Rejected,
        payload: Vec::new(),
    });
    app.update();
    let text = report(&mut app)?;
    assert!(text.contains("The server refused the boss reward chest request."));
    assert!(text.contains("Catalogue Champion | 2 items | death 07070707070770078007070707070707"));
    Ok(())
}

fn boss_command(
    app: &mut App,
    kind: u32,
) -> Result<oteryn_client_runtime::raw_feature::FeatureCommand, Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    let mut receiver = app
        .world_mut()
        .non_send_mut::<tokio::sync::mpsc::UnboundedReceiver<PlayCommand>>();
    std::iter::from_fn(|| receiver.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::Feature(command) if command.kind == kind => Some(command),
            _ => None,
        })
        .ok_or_else(|| format!("missing boss command {kind}").into())
}

fn publish_boss_result(outbox: &crate::play::Outbox, command_id: u64, payload: Vec<u8>) {
    outbox.bevy_bosstiary_result(&oteryn_session::GatedCommandResult {
        command_id,
        server_sequence: command_id,
        status: oteryn_session::CommandStatus::Accepted,
        payload,
    });
}

fn load_boss_name(app: &mut App, outbox: &crate::play::Outbox) -> TestResult {
    use oteryn_client_runtime::boss_encounter::catalogue::{Entry, Page};
    outbox.bevy_bosstiary_initialize();
    ui::toolbar::open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        ui::Control::Panel("bosstiary"),
    );
    assert!(boss_command(app, 133)?.payload.starts_with(b"BCT1"));
    publish_boss_result(
        outbox,
        2,
        Page {
            next: None,
            points: 0,
            entries: vec![Entry {
                key: "oteryn:creature.known".into(),
                name: "Catalogue Champion".into(),
                category: 1,
                kills: 0,
                thresholds: [5, 10, 20],
                points: [10, 30, 60],
                look: 1,
                object: false,
            }],
        }
        .encode()
        .ok_or("catalogue")?,
    );
    ui::toolbar::open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        ui::Control::Panel("bosstiary"),
    );
    Ok(())
}

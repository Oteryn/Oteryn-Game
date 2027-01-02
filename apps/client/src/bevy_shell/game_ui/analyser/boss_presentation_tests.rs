use super::*;
use crate::bevy_shell::game_ui::portraits::Portrait;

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
    let ready = |name: &str| (name.to_owned(), "No Cooldown".to_owned());
    let rows = bosses(&mut app);
    assert!(rows.contains(&ready("Catalogue Champion")), "{rows:?}");
    assert!(rows.contains(&ready("Unknown Champion")), "{rows:?}");
    // Only the boss of the loaded list has a creature to show.
    let world = app.world_mut();
    let portraits: Vec<_> = world
        .query::<(&Portrait, &ChildOf)>()
        .iter(world)
        .filter_map(|(portrait, row)| {
            let link = world.get::<boss_rows::BossLink>(row.parent())?;
            Some((link.1.clone(), portrait.look))
        })
        .collect();
    assert_eq!(portraits, [("oteryn:boss.known".to_owned(), 1)]);
    assert!(!report(&mut app)?.contains("Catalogue Champion"));
    click_caption(&mut app, "Catalogue Champion")?;
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert_eq!(
        link.boss_encounter_panel().fields[0],
        "oteryn:creature.known"
    );
    assert!(owner.settings.preferences.panel_visible("bosstiary"));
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
    let settled = report(&mut app)?;
    click_caption(&mut app, "Refresh rewards")?;
    assert!(boss_command(&mut app, 340)?.payload.is_empty());
    app.update();
    // The open question neither adds nor takes a line.
    assert_eq!(report(&mut app)?, settled);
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

#[test]
fn cooldown_link_selects_exact_boss_without_cached_name() -> TestResult {
    follow_cooldown_link(None)
}

#[test]
fn cooldown_link_selects_exact_boss_with_overlong_name() -> TestResult {
    follow_cooldown_link(Some(&"A".repeat(49)))
}

#[test]
fn cooldown_link_selects_exact_boss_past_matching_decoy() -> TestResult {
    follow_cooldown_link(Some("Target"))
}

fn follow_cooldown_link(cached_name: Option<&str>) -> TestResult {
    use oteryn_client_runtime::boss_encounter::{
        self as wire,
        catalogue::{Entry, Page, Query},
    };
    let room = "oteryn:boss.target";
    let creature = "oteryn:creature.target";
    let entry = |key: &str, name: &str| Entry {
        key: key.into(),
        name: name.into(),
        category: 1,
        kills: 0,
        thresholds: [5, 10, 20],
        points: [10, 30, 60],
        look: 1,
        object: false,
    };
    let (mut app, outbox) = app()?;
    super::super::super::cyclopedia_tracker::install(&mut app);
    outbox.bevy_bosstiary_initialize();
    if let Some(name) = cached_name {
        ui::toolbar::open_toolbar(
            &mut app.world_mut().non_send_mut::<HostOwner>(),
            ui::Control::Panel("bosstiary"),
        );
        boss_command(&mut app, 133)?;
        publish_boss_result(
            &outbox,
            1,
            Page {
                next: None,
                points: 0,
                entries: vec![
                    entry("oteryn:creature.decoy", "Target Decoy"),
                    entry(creature, name),
                ],
            }
            .encode()
            .ok_or("cached catalogue")?,
        );
    }
    select(&mut app, Tool::Bosses)?;
    boss_command(&mut app, 133)?;
    publish_boss_result(
        &outbox,
        2,
        wire::encode_cooldown_list(
            100,
            &[wire::BossCooldownEntry {
                boss_key: room.into(),
                available_at_unix_ms: 100,
            }],
            false,
        )
        .map_err(|error| format!("{error:?}"))?,
    );
    app.update();
    click_caption(&mut app, cached_name.unwrap_or("Target"))?;
    let target = |app: &App| -> Result<String, Box<dyn std::error::Error>> {
        let owner = app.world().non_send::<HostOwner>();
        Ok(owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .boss_encounter_panel()
            .fields[0]
            .clone())
    };
    if cached_name.is_some() {
        // The list is loaded: the boss is selected without asking the server again.
        assert_eq!(target(&app)?, creature);
        assert!(boss_command(&mut app, 133).is_err());
        return Ok(());
    }
    let query = Query::decode(&boss_command(&mut app, 133)?.payload).ok_or("first query")?;
    assert_eq!((query.after, query.search.as_str()), (0, ""));

    publish_boss_result(
        &outbox,
        3,
        Page {
            next: Some(1),
            points: 0,
            entries: vec![entry("oteryn:creature.decoy", "Target Decoy")],
        }
        .encode()
        .ok_or("first page")?,
    );
    app.update();
    assert!(target(&app)?.is_empty(), "decoy became the selected boss");
    let next = Query::decode(&boss_command(&mut app, 133)?.payload).ok_or("next query")?;
    assert_eq!(next, Query { after: 1, ..query });
    publish_boss_result(
        &outbox,
        4,
        Page {
            next: None,
            points: 0,
            entries: vec![entry(creature, "Target")],
        }
        .encode()
        .ok_or("target page")?,
    );
    app.update();
    assert_eq!(target(&app)?, creature);
    Ok(())
}

#[test]
fn a_boss_cooldown_counts_down_without_another_refresh() -> TestResult {
    use oteryn_client_runtime::boss_encounter as wire;
    fn remaining(app: &mut App) -> Result<u64, Box<dyn std::error::Error>> {
        Ok(bosses(app)
            .iter()
            .find_map(|(name, time)| {
                (name == "Catalogue Champion").then(|| time.strip_suffix('s'))?
            })
            .ok_or("cooldown row")?
            .parse()?)
    }
    let (mut app, outbox) = app()?;
    load_boss_name(&mut app, &outbox)?;
    select(&mut app, Tool::Bosses)?;
    click_caption(&mut app, "Refresh cooldowns")?;
    boss_command(&mut app, 133)?;
    publish_boss_result(
        &outbox,
        3,
        wire::encode_cooldown_list(
            100,
            &[wire::BossCooldownEntry {
                boss_key: "oteryn:boss.known".into(),
                available_at_unix_ms: 60_100,
            }],
            false,
        )
        .map_err(|error| format!("{error:?}"))?,
    );
    app.update();
    let first = remaining(&mut app)?;
    assert!((50..=60).contains(&first));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while remaining(&mut app)? >= first {
        assert!(
            std::time::Instant::now() < deadline,
            "the shown cooldown stands still at {first} s"
        );
        std::thread::yield_now();
        app.update();
    }
    assert!(
        boss_command(&mut app, 133).is_err(),
        "the countdown must not ask the server"
    );
    Ok(())
}

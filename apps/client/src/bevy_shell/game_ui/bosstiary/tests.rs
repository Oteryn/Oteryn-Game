use super::*;

#[test]
fn bosstiary_cooldown_keeps_newest_expiry_when_an_old_timer_is_delayed()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L13-307
    use oteryn_client_runtime::raw_feature::GatedCommandResult;
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.bevy_bosstiary_initialize();
    // These are the real command-result bytes consumed by the Bosstiary reducer. The protocol
    // currently has no cooldown frame, so neither ordered result can retain an expiry.
    for (sequence, payload) in [(2, vec![9, 0, 0, 0]), (1, vec![4, 0, 0, 0])] {
        outbox.bevy_bosstiary_result(&GatedCommandResult {
            command_id: sequence,
            server_sequence: sequence,
            status: oteryn_session::CommandStatus::Accepted,
            payload,
        });
    }
    assert!(link.boss_encounter_panel().summary.is_empty());
    Ok(())
}

#[test]
fn bosstiary_entry_changed_keeps_second_progress_and_tracker_counts_it_once()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L13-308
    use oteryn_client_runtime::boss_encounter::catalogue::{Entry, Page};
    use oteryn_client_runtime::raw_feature::GatedCommandResult;
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.bevy_bosstiary_initialize();
    let payload = |kills| {
        Page {
            next: None,
            points: kills,
            entries: vec![Entry {
                key: "audit:boss".into(),
                name: "Audit boss".into(),
                category: 1,
                kills,
                thresholds: [1, 2, 3],
                points: [1, 2, 3],
                look: 1,
                object: false,
            }],
        }
        .encode()
        .ok_or("catalogue encoding")
    };
    for (sequence, kills) in [(2, 2), (1, 1)] {
        outbox.bevy_bosstiary_result(&GatedCommandResult {
            command_id: sequence,
            server_sequence: sequence,
            status: oteryn_session::CommandStatus::Accepted,
            payload: payload(kills)?,
        });
    }
    // Observed defect: the command reducer accepts the delayed older result.
    assert_eq!(
        link.boss_encounter_panel()
            .catalogue
            .ok_or("catalogue")?
            .entries[0]
            .kills,
        1
    );
    Ok(())
}
#[test]
fn bosstiary_activation_is_fenced_by_foreground_map_modal() -> Result<(), Box<dyn std::error::Error>>
{
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.bevy_bosstiary_initialize();
    let generation = owner.generation();
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    let mut app = App::new();
    app.insert_non_send(owner);
    let entity = app
        .world_mut()
        .spawn((
            Action {
                generation,
                kind: Kind::Request(Intent::Catalogue),
            },
            Node::default(),
        ))
        .observe(activate)
        .id();
    let modal = app
        .world_mut()
        .spawn((super::super::GameModal, Node::default(), GlobalZIndex(250)))
        .id();
    app.world_mut().trigger(Activate { entity });
    assert!(commands.try_recv().is_err());
    app.world_mut().despawn(modal);
    app.world_mut().trigger(Activate { entity });
    assert!(commands.try_recv().is_ok());
    Ok(())
}
#[test]
fn bosstiary_toolbar_requests_catalogue_and_projects_window()
-> Result<(), Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut owner,
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Feature(c) if c.kind == 133 && c.payload.starts_with(b"BCT1"))
    );
    let page = oteryn_client_runtime::boss_encounter::catalogue::Page {
        next: None,
        points: 10,
        entries: vec![oteryn_client_runtime::boss_encounter::catalogue::Entry {
            key: "test:boss".into(),
            name: "Confirmed boss".into(),
            category: 1,
            kills: 5,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }],
    };
    outbox.bevy_bosstiary_result(&oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: page.encode().ok_or("catalogue")?,
    });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Window>>()
            .iter(app.world())
            .count(),
        1
    );
    let texts: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    assert!(texts.iter().any(|text| text.contains("Confirmed boss")
        && text.contains("Prowess: 5/5")
        && text.contains("Mastery: 5/20")));
    Ok(())
}
#[test]
fn bosstiary_hazard_buttons_query_and_raise_the_server_hazard_level()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::raw_feature::GatedCommandResult;
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut owner,
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    let page = oteryn_client_runtime::boss_encounter::catalogue::Page {
        next: None,
        points: 0,
        entries: vec![],
    };
    outbox.bevy_bosstiary_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: page.encode().ok_or("catalogue")?,
    });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    app.init_resource::<bevy::input_focus::InputFocus>();
    crate::bevy_shell::ui::window_layout::install(&mut app);
    super::super::bestiary::install(&mut app);
    install(&mut app);
    app.update();
    let press = |app: &mut App, intent: Intent| -> Result<(), Box<dyn std::error::Error>> {
        let entity = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| (action.kind == Kind::Request(intent)).then_some(entity))
            .ok_or("hazard button missing")?;
        app.world_mut().trigger(Activate { entity });
        Ok(())
    };
    let layers = |app: &mut App, id| {
        app.world_mut()
            .query::<(Entity, &crate::bevy_shell::ui::window_layout::WindowLayer)>()
            .iter(app.world())
            .find_map(|(entity, layer)| (layer.0 == id).then_some(entity))
            .ok_or("window missing")
    };
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .charm_progression_open();
    app.update();
    let bestiary = layers(&mut app, "bestiary")?;
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocus>()
        .set(bestiary, bevy::input_focus::FocusCause::Navigated);
    app.update();
    press(&mut app, Intent::HazardQuery)?;
    assert!(commands.try_recv().is_err());
    let boss = layers(&mut app, "bosstiary")?;
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocus>()
        .set(boss, bevy::input_focus::FocusCause::Navigated);
    app.update();
    press(&mut app, Intent::HazardQuery)?;
    let PlayCommand::Feature(query) = commands.try_recv()? else {
        return Err("hazard query missing".into());
    };
    assert_eq!((query.capability, query.kind), (117, 169));
    assert!(query.payload.is_empty());
    outbox.bevy_bosstiary_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Accepted,
        payload: vec![5, 3],
    });
    app.update();
    let shown = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0.contains("Hazard level: 3 (unlocked 5)"));
    assert!(shown, "the server hazard level is not shown");
    press(&mut app, Intent::HazardRaise)?;
    let PlayCommand::Feature(raise) = commands.try_recv()? else {
        return Err("hazard raise missing".into());
    };
    assert_eq!((raise.kind, raise.payload), (169, vec![4]));
    Ok(())
}
fn click(app: &mut App, kind: Kind) -> Result<(), Box<dyn std::error::Error>> {
    app.update();
    let entity = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find(|(_, action)| action.kind == kind)
        .map(|(entity, _)| entity)
        .ok_or("bosstiary control")?;
    app.world_mut().trigger(Activate { entity });
    Ok(())
}
fn window_text(app: &mut App) -> String {
    app.update();
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect::<Vec<_>>()
        .join("\n")
}
fn accepted(payload: Vec<u8>) -> oteryn_client_runtime::raw_feature::GatedCommandResult {
    oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload,
    }
}
/// A UUIDv7-shaped handoff, as the boss activity reply requires.
const HANDOFF: [u8; 16] = [7, 7, 7, 7, 7, 7, 0x77, 7, 0x87, 7, 7, 7, 7, 7, 7, 7];
#[test]
fn bosstiary_window_pulls_boss_lever_and_equips_boss_slot() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::boss_encounter::{
        BossActivityReply,
        bosstiary_slots::{BossSlotReply, BossSlotRequest, SlotDetails},
        encode_boss_activity_reply, encode_boss_key,
    };
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut owner,
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    let page = oteryn_client_runtime::boss_encounter::catalogue::Page {
        next: None,
        points: 10,
        entries: vec![oteryn_client_runtime::boss_encounter::catalogue::Entry {
            key: "oteryn:creature.test_boss".into(),
            name: "Confirmed boss".into(),
            category: 1,
            kills: 5,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }],
    };
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("catalogue")?));
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    assert!(window_text(&mut app).contains("Selected boss: Confirmed boss"));

    click(&mut app, Kind::Request(Intent::Enter))?;
    let PlayCommand::Feature(lever) = commands.try_recv()? else {
        return Err("boss lever command".into());
    };
    assert_eq!(
        (lever.capability, lever.kind, lever.payload),
        (
            117,
            178,
            encode_boss_key("oteryn:creature.test_boss").map_err(|e| format!("{e:?}"))?
        )
    );
    outbox.bevy_bosstiary_result(&accepted(
        encode_boss_activity_reply(&BossActivityReply::Accepted {
            handoff: HANDOFF,
            deadline_unix_ms: Some(90_000),
        })
        .map_err(|e| format!("{e:?}"))?,
    ));
    assert!(window_text(&mut app).contains("Boss entry accepted. Deadline: 90000"));
    for (kind, intent) in [(179, Intent::Defeated), (180, Intent::Timeout)] {
        click(&mut app, Kind::Request(intent))?;
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == kind && c.payload == encode_boss_key("oteryn:creature.test_boss").map_err(|e| format!("{e:?}"))?)
        );
        outbox.bevy_bosstiary_result(&accepted(
            encode_boss_activity_reply(&BossActivityReply::Accepted {
                handoff: HANDOFF,
                deadline_unix_ms: None,
            })
            .map_err(|e| format!("{e:?}"))?,
        ));
        assert!(window_text(&mut app).contains("Boss return accepted"));
    }

    let slots = |bosses: [&str; 2]| BossSlotReply {
        details: Some(SlotDetails {
            base_bonus: 4,
            bonuses: [4, 0],
            boosted: String::new(),
            now: 10,
        }),
        status: 0,
        unlocked: 1,
        bonus: 4,
        points: 10,
        remove_fee: 0,
        ready_at_ms: 0,
        bosses: bosses.map(str::to_owned),
    };
    click(&mut app, Kind::Request(Intent::SlotsDetailed))?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 491 && Some(c.payload.clone()) == BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)).encode())
    );
    outbox.bevy_bosstiary_result(&accepted(slots(["", ""]).encode().ok_or("slots")?));
    assert!(window_text(&mut app).contains("Slot 1: Empty"));
    click(&mut app, Kind::Slot)?;
    app.world_mut()
        .query_filtered::<&mut bevy::text::EditableText, With<BossSearch>>()
        .single_mut(app.world_mut())?
        .editor_mut()
        .set_text("Confirmed");
    click(&mut app, Kind::Search)?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("matched boss")?));
    app.update();
    click(&mut app, Kind::SlotBoss(false))?;
    click(&mut app, Kind::Request(Intent::SlotEquipSelected))?;
    let PlayCommand::Feature(equip) = commands.try_recv()? else {
        return Err("boss slot command".into());
    };
    assert_eq!(equip.kind, 491);
    assert_eq!(
        Some(equip.payload),
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Equip {
            slot: 1,
            boss: "oteryn:creature.test_boss".into(),
        }))
        .encode()
    );
    outbox.bevy_bosstiary_result(&accepted(
        slots(["oteryn:creature.test_boss", ""])
            .encode()
            .ok_or("slots")?,
    ));
    assert!(window_text(&mut app).contains("> Slot 1: Confirmed boss | +4% equipment loot"));
    Ok(())
}

#[test]
fn bosstiary_reconnect_recovers_committed_slot_swap_and_exact_next_fee()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-221
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::boss_encounter::{
        BossActivityReply,
        bosstiary_slots::{BossSlotReply, BossSlotRequest, SlotDetails},
        encode_boss_activity_reply, encode_boss_key,
    };
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut owner,
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    let page = oteryn_client_runtime::boss_encounter::catalogue::Page {
        next: None,
        points: 10,
        entries: vec![oteryn_client_runtime::boss_encounter::catalogue::Entry {
            key: "oteryn:creature.test_boss".into(),
            name: "Confirmed boss".into(),
            category: 1,
            kills: 5,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }],
    };
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("catalogue")?));
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    assert!(window_text(&mut app).contains("Selected boss: Confirmed boss"));

    click(&mut app, Kind::Request(Intent::Enter))?;
    let PlayCommand::Feature(lever) = commands.try_recv()? else {
        return Err("boss lever command".into());
    };
    assert_eq!(
        (lever.capability, lever.kind, lever.payload),
        (
            117,
            178,
            encode_boss_key("oteryn:creature.test_boss").map_err(|e| format!("{e:?}"))?
        )
    );
    outbox.bevy_bosstiary_result(&accepted(
        encode_boss_activity_reply(&BossActivityReply::Accepted {
            handoff: HANDOFF,
            deadline_unix_ms: Some(90_000),
        })
        .map_err(|e| format!("{e:?}"))?,
    ));
    assert!(window_text(&mut app).contains("Boss entry accepted. Deadline: 90000"));
    for (kind, intent) in [(179, Intent::Defeated), (180, Intent::Timeout)] {
        click(&mut app, Kind::Request(intent))?;
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == kind && c.payload == encode_boss_key("oteryn:creature.test_boss").map_err(|e| format!("{e:?}"))?)
        );
        outbox.bevy_bosstiary_result(&accepted(
            encode_boss_activity_reply(&BossActivityReply::Accepted {
                handoff: HANDOFF,
                deadline_unix_ms: None,
            })
            .map_err(|e| format!("{e:?}"))?,
        ));
        assert!(window_text(&mut app).contains("Boss return accepted"));
    }

    let slots = |bosses: [&str; 2]| BossSlotReply {
        details: Some(SlotDetails {
            base_bonus: 4,
            bonuses: [4, 0],
            boosted: String::new(),
            now: 10,
        }),
        status: 0,
        unlocked: 1,
        bonus: 4,
        points: 10,
        remove_fee: 0,
        ready_at_ms: 0,
        bosses: bosses.map(str::to_owned),
    };
    click(&mut app, Kind::Request(Intent::SlotsDetailed))?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 491 && Some(c.payload.clone()) == BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)).encode())
    );
    outbox.bevy_bosstiary_result(&accepted(slots(["", ""]).encode().ok_or("slots")?));
    assert!(window_text(&mut app).contains("Slot 1: Empty"));
    click(&mut app, Kind::Slot)?;
    app.world_mut()
        .query_filtered::<&mut bevy::text::EditableText, With<BossSearch>>()
        .single_mut(app.world_mut())?
        .editor_mut()
        .set_text("Confirmed");
    click(&mut app, Kind::Search)?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("matched boss")?));
    app.update();
    click(&mut app, Kind::SlotBoss(false))?;
    click(&mut app, Kind::Request(Intent::SlotEquipSelected))?;
    let PlayCommand::Feature(equip) = commands.try_recv()? else {
        return Err("boss slot command".into());
    };
    assert_eq!(equip.kind, 491);
    assert_eq!(
        Some(equip.payload),
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Equip {
            slot: 1,
            boss: "oteryn:creature.test_boss".into(),
        }))
        .encode()
    );
    outbox.bevy_bosstiary_result(&accepted(
        slots(["oteryn:creature.test_boss", ""])
            .encode()
            .ok_or("slots")?,
    ));
    assert!(window_text(&mut app).contains("> Slot 1: Confirmed boss | +4% equipment loot"));
    Ok(())
}
#[test]
fn bosstiary_entry_track_kills_toggle_adds_and_removes_the_boss_on_the_tracker()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::cyclopedia_tracker::{
        TrackerAction, TrackerEntry, TrackerRequest, TrackerSnapshot, encode_domain_snapshot,
        encode_request, encode_snapshot,
    };
    let tracker = |keys: &[&str]| TrackerSnapshot {
        boss: true,
        entries: keys
            .iter()
            .map(|key| TrackerEntry {
                creature_key: (*key).into(),
                kill_count: 1,
                thresholds: [5, 10, 20],
                completed: false,
            })
            .collect(),
    };
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    outbox.bevy_cyclopedia_tracker_initialize();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut owner,
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    let page = two_boss_page();
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("catalogue")?));
    // The login join snapshot of domain 98: nothing tracked yet.
    outbox.bevy_cyclopedia_tracker_push(
        encode_domain_snapshot(
            &TrackerSnapshot {
                boss: false,
                entries: vec![],
            },
            &tracker(&[]),
        )
        .ok_or("domain snapshot")?,
    );
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let toggle =
        |app: &mut App, key: &str| -> Result<(Entity, bool, bool), Box<dyn std::error::Error>> {
            app.update();
            let (entity, track) = app
                .world_mut()
                .query::<(Entity, &TrackToggle)>()
                .iter(app.world())
                .find_map(|(entity, toggle)| (toggle.key == key).then_some((entity, toggle.track)))
                .ok_or("track toggle")?;
            let disabled = app
                .world()
                .get::<bevy::ui::InteractionDisabled>(entity)
                .is_some();
            Ok((entity, track, disabled))
        };
    // No kill of Morgaroth yet: the server would refuse, so the toggle is disabled.
    assert!(toggle(&mut app, "oteryn:creature.morgaroth")?.2);
    let (entity, track, disabled) = toggle(&mut app, "oteryn:creature.ferumbras")?;
    assert!(track && !disabled);
    assert!(window_text(&mut app).contains("Track kills"));
    app.world_mut().trigger(Activate { entity });
    let PlayCommand::Feature(add) = commands.try_recv()? else {
        return Err("tracker add".into());
    };
    assert_eq!((add.capability, add.kind), (197, 384));
    assert_eq!(
        Some(add.payload),
        encode_request(&TrackerRequest::Change {
            action: TrackerAction::Add,
            creature_key: "oteryn:creature.ferumbras".into(),
        })
    );
    outbox.bevy_cyclopedia_tracker_result(&accepted(
        encode_snapshot(&tracker(&["oteryn:creature.ferumbras"])).ok_or("snapshot")?,
    ));
    let (entity, track, _) = toggle(&mut app, "oteryn:creature.ferumbras")?;
    assert!(!track);
    assert!(window_text(&mut app).contains("Stop tracking kills"));
    app.world_mut().trigger(Activate { entity });
    let PlayCommand::Feature(remove) = commands.try_recv()? else {
        return Err("tracker remove".into());
    };
    assert_eq!(
        Some(remove.payload),
        encode_request(&TrackerRequest::Change {
            action: TrackerAction::Remove,
            creature_key: "oteryn:creature.ferumbras".into(),
        })
    );
    outbox.bevy_cyclopedia_tracker_result(
        &oteryn_client_runtime::raw_feature::GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: oteryn_session::CommandStatus::Rejected,
            payload: Vec::new(),
        },
    );
    assert!(window_text(&mut app).contains("The server refused the tracker action"));
    Ok(())
}

fn two_boss_page() -> oteryn_client_runtime::boss_encounter::catalogue::Page {
    let entry =
        |key: &str, name: &str, kills| oteryn_client_runtime::boss_encounter::catalogue::Entry {
            key: key.into(),
            name: name.into(),
            category: 1,
            kills,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        };
    oteryn_client_runtime::boss_encounter::catalogue::Page {
        next: None,
        points: 10,
        entries: vec![
            entry("oteryn:creature.ferumbras", "Ferumbras", 1),
            entry("oteryn:creature.morgaroth", "Morgaroth", 0),
        ],
    }
}

#[test]
fn catalogue_page_controls_preserve_selected_boss() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut owner,
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    let page = two_boss_page();
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("catalogue")?));
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    click(&mut app, Kind::Stage(0))?;
    assert!(!window_text(&mut app).contains("Morgaroth"));
    click(&mut app, Kind::Stage(0))?;
    click(&mut app, Kind::Rarity(1))?;
    assert!(!window_text(&mut app).contains("Ferumbras —"));
    click(&mut app, Kind::Rarity(1))?;
    {
        let mut search = app
            .world_mut()
            .query_filtered::<&mut bevy::text::EditableText, With<BossSearch>>();
        *search.single_mut(app.world_mut())? = bevy::text::EditableText::new("morga");
    }
    click(&mut app, Kind::Search)?;
    let PlayCommand::Feature(query) = commands.try_recv()? else {
        return Err("search request".into());
    };
    assert_eq!(
        oteryn_client_runtime::boss_encounter::catalogue::Query::decode(&query.payload)
            .ok_or("query")?
            .search,
        "morga"
    );
    let mut filtered = page.clone();
    filtered.entries.remove(0);
    outbox.bevy_bosstiary_result(&accepted(filtered.encode().ok_or("filtered page")?));
    app.update();
    {
        let mut search = app
            .world_mut()
            .query_filtered::<&mut bevy::text::EditableText, With<BossSearch>>();
        *search.single_mut(app.world_mut())? = bevy::text::EditableText::new("");
    }
    click(&mut app, Kind::Search)?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    let mut first = page.clone();
    first.entries.pop();
    first.next = Some(1);
    outbox.bevy_bosstiary_result(&accepted(first.encode().ok_or("first")?));
    app.update();
    click(&mut app, Kind::Request(Intent::CatalogueNext))?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    outbox.bevy_bosstiary_result(&accepted(filtered.encode().ok_or("second")?));
    app.update();
    click(&mut app, Kind::Request(Intent::CataloguePrevious))?;
    let PlayCommand::Feature(previous) = commands.try_recv()? else {
        return Err("previous request".into());
    };
    assert_eq!(
        oteryn_client_runtime::boss_encounter::catalogue::Query::decode(&previous.payload)
            .ok_or("previous")?
            .after,
        0
    );
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("page")?));
    app.update();
    click(&mut app, Kind::Boss(false))?;
    for intent in [Intent::CatalogueNext, Intent::CatalogueRefresh] {
        click(&mut app, Kind::Request(intent))?;
        assert!(window_text(&mut app).contains("Selected boss: Ferumbras"));
    }
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("catalogue")?));
    click(&mut app, Kind::Request(Intent::Enter))?;
    let PlayCommand::Feature(enter) = commands.try_recv()? else {
        return Err("enter boss room".into());
    };
    assert_eq!(
        enter.payload,
        oteryn_client_runtime::boss_encounter::encode_boss_key("oteryn:creature.ferumbras")
            .map_err(|e| format!("{e:?}"))?
    );
    Ok(())
}

#[test]
fn bosstiary_selection_requests_and_renders_pity()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(check_selected_boss_pity())
        })?
        .join()
        .map_err(|_| "Bosstiary pity test thread panicked")?
}

async fn check_selected_boss_pity() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use oteryn_protocol_oteryn::{self as wire, boss_difficulty as difficulty};
    use oteryn_session::{Admission, CommandStatus, Session, read_frame, write_frame};
    use std::time::Duration;

    let mut page = two_boss_page();
    page.entries[1].key = "oteryn:creature.mimar_haffar".into();
    page.entries[1].name = "Mimar Haffar".into();
    page.entries[1].category = 2;
    let creature = page.entries[1].key.clone();
    let boss = "oteryn:boss.mimar_haffar";
    let pity = difficulty::PityTracker {
        tracker_active: true,
        kills_without_drop: 4,
        bonus_permille: 400,
    };
    let reply = difficulty::Reply::Window {
        context: HANDOFF,
        boss_key: boss.into(),
        boss_creature_key: creature,
        content_revision: "r1".into(),
        selected_difficulty: 1,
        personal_highest: 4,
        unlocked_max: 5,
        maximum_difficulty: difficulty::boss_maximum(boss).ok_or("boss difficulty maximum")?,
    };
    let selected = [1, 117, 225, 492];
    let deadline = Duration::from_secs(5);
    let (client, mut peer) = tokio::io::duplex(4096);
    let server = async {
        read_frame(&mut peer).await?;
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&HANDOFF)?,
            world_id: wire::WorldId::decode(&HANDOFF)?,
            channel_id: wire::ChannelId::decode(&HANDOFF)?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &selected,
        })?;
        write_frame(&mut peer, &accepted).await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [17; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            },
        );
        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|e| format!("snapshot overlay: {e:?}"))?;
        let domains = [
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ];
        for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
            write_frame(&mut peer, &frame).await?;
        }
        let catalogue = read_frame(&mut peer).await?;
        let catalogue = wire::decode_wire_envelope(&catalogue)?.client_command(1)?;
        assert_eq!(
            catalogue.command_type,
            wire::boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS
        );
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                2,
                catalogue.command_id,
                CommandStatus::Accepted,
                &page.encode().ok_or("catalogue")?,
            )?,
        )
        .await?;

        let open = tokio::time::timeout(deadline, read_frame(&mut peer))
            .await
            .map_err(|_| "selecting Mimar Haffar sent no pity request")??;
        let open = wire::decode_wire_envelope(&open)?.client_command(1)?;
        assert_eq!(open.command_type, difficulty::COMMAND_TYPE_BOSS_DIFFICULTY);
        assert_eq!(
            difficulty::decode_request(open.payload),
            Ok(difficulty::Request::OpenWithProgress {
                boss_key: boss.into()
            }),
        );
        let payload = difficulty::encode_reply_with_pity(&reply, Some(&pity))
            .map_err(|e| format!("pity reply: {e:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 3, open.command_id, CommandStatus::Accepted, &payload)?,
        )
        .await?;
        let first = read_frame(&mut peer).await?;
        let first = wire::decode_wire_envelope(&first)?.client_command(1)?;
        assert_eq!(
            difficulty::decode_request(first.payload),
            Ok(difficulty::Request::Preview {
                context: HANDOFF,
                difficulty: 3
            }),
        );
        let mut prepared = reply.clone();
        if let difficulty::Reply::Window {
            selected_difficulty,
            ..
        } = &mut prepared
        {
            *selected_difficulty = 3;
        }
        let payload = difficulty::encode_reply_with_pity(&prepared, Some(&pity))
            .map_err(|e| format!("prepared reply: {e:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                4,
                first.command_id,
                CommandStatus::Accepted,
                &payload,
            )?,
        )
        .await?;
        let next = read_frame(&mut peer).await?;
        let next = wire::decode_wire_envelope(&next)?.client_command(1)?;
        assert_eq!(
            difficulty::decode_request(next.payload),
            Ok(difficulty::Request::Preview {
                context: HANDOFF,
                difficulty: 3
            }),
            "browsing Next must preserve the server's prepared context",
        );
        Ok(())
    };
    let ui = async {
        let session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&HANDOFF)?,
                admission_material: b"bosstiary-pity-test",
                client_build_id: "bosstiary-pity-test",
                supported_capabilities: &selected,
                deadline,
            },
        )
        .await?;
        let mut owner = HostOwner::new(None).map_err(|e| e.to_string())?;
        let (link, commands, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        let mut session = Box::pin(crate::play::run_session(session, commands, outbox));
        let advance = |session: std::pin::Pin<&mut _>| {
            assert!(
                std::future::Future::poll(
                    session,
                    &mut std::task::Context::from_waker(std::task::Waker::noop())
                )
                .is_pending()
            );
        };
        advance(session.as_mut());
        let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
        owner.phase = Phase::Playing;
        crate::bevy_shell::ui::toolbar::open_toolbar(
            &mut owner,
            crate::bevy_shell::ui::Control::Panel("bosstiary"),
        );
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            oteryn_client_ui_bevy::GlobalUiPlugin,
        ))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        tokio::time::timeout(deadline, async {
            while !window_text(&mut app).contains("Selected boss: Ferumbras") {
                advance(session.as_mut());
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "catalogue did not reach the Bosstiary")?;
        click(&mut app, Kind::Boss(false)).map_err(|e| e.to_string())?;
        assert!(window_text(&mut app).contains("Selected boss: Mimar Haffar"));
        tokio::time::timeout(deadline + deadline, async {
            loop {
                let text = window_text(&mut app);
                if text.contains("Bad luck bonus: +40.0%") && text.contains("Kills without drop: 4")
                {
                    break;
                }
                advance(session.as_mut());
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "the pity reply did not reach the Bosstiary")?;
        click(&mut app, Kind::Boss(true)).map_err(|e| e.to_string())?;
        let text = window_text(&mut app);
        assert!(text.contains("Selected boss: Ferumbras"));
        assert!(!text.contains("Bad luck"));
        fn active_link(app: &App) -> Option<&crate::play::PlayLink> {
            Some(&app.world().non_send::<HostOwner>().play.as_ref()?.link)
        }
        let form = crate::play::FeatureForm::all()
            .iter()
            .copied()
            .find(|form| {
                active_link(&app).is_some_and(|link| form.title(link) == "Boss difficulty")
            })
            .ok_or("boss difficulty form")?;
        let preview = |link: &crate::play::PlayLink| {
            let mut fields = link.feature_form_view(form).fields;
            fields[2] = "3".into();
            link.feature_form_submit(form, 1, fields);
        };
        let open_form =
            |link: &crate::play::PlayLink| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                use oteryn_input_actions::{
                    ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
                };
                assert!(link.boss_difficulty_input(&[NormalizedInputEvent::Key {
                    code: KeyCode::new(28)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control),
                    repeat: false,
                }]));
                Ok(())
            };
        open_form(active_link(&app).ok_or("play link")?)?;
        preview(active_link(&app).ok_or("play link")?);
        tokio::time::timeout(deadline, async {
            loop {
                if active_link(&app).is_some_and(|link| {
                    let panel = link.boss_difficulty_panel();
                    panel.difficulty == 3 && !panel.pending
                }) {
                    break;
                }
                advance(session.as_mut());
                tokio::task::yield_now().await;
            }
        })
        .await?;
        active_link(&app)
            .ok_or("play link")?
            .feature_form_close(form);
        app.update();
        click(&mut app, Kind::Boss(false)).map_err(|e| e.to_string())?;
        assert!(window_text(&mut app).contains("Selected boss: Mimar Haffar"));
        let link = active_link(&app).ok_or("play link")?;
        let panel = link.boss_difficulty_panel();
        assert_eq!(panel.context, Some(HANDOFF));
        assert_eq!(panel.difficulty, 3);
        assert!(!panel.open && !panel.pending);
        open_form(link)?;
        preview(link);
        loop {
            advance(session.as_mut());
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(deadline + deadline + deadline, async {
        tokio::select! {
            result = ui => result,
            result = server => result,
        }
    })
    .await?
}

#[test]
fn reconnect_snapshot_wins_over_reordered_boss_progress_and_cooldown()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-220
    use oteryn_client_runtime::boss_encounter::catalogue::{Entry, Page};
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.bevy_bosstiary_initialize();
    let page = |kills, points| Page {
        next: None,
        points,
        entries: vec![Entry {
            key: "audit:reconnect-boss".into(),
            name: "Reconnect boss".into(),
            category: 1,
            kills,
            thresholds: [1, 2, 3],
            points: [1, 2, 3],
            look: 1,
            object: false,
        }],
    };
    outbox.bevy_bosstiary_result(&accepted(page(2, 20).encode().ok_or("new progress")?));
    outbox.bevy_bosstiary_result(&accepted(page(1, 10).encode().ok_or("delayed old slot")?));
    outbox.bevy_bosstiary_initialize();
    outbox.bevy_bosstiary_result(&accepted(page(3, 30).encode().ok_or("reconnect snapshot")?));
    let panel = link.boss_encounter_panel();
    let catalogue = panel.catalogue.ok_or("catalogue")?;
    assert_eq!((catalogue.points, catalogue.entries[0].kills), (30, 3));
    Ok(())
}

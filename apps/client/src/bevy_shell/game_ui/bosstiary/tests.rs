#[path = "activity_refusal_tests.rs"]
mod activity_refusals;
#[path = "batch24_slot.rs"]
mod batch24_slot;
#[path = "batch25_lever.rs"]
mod batch25_lever;
#[path = "batch28_hazard.rs"]
mod batch28_hazard;
#[path = "batch32_leave.rs"]
mod batch32_leave;
#[path = "batch33_tracker.rs"]
mod batch33_tracker;
#[path = "confirm_cases.rs"]
mod confirm_cases;
#[path = "order_cases.rs"]
mod order_cases;
#[path = "progress_cases.rs"]
mod progress_cases;
#[path = "window_cases.rs"]
mod window_cases;

use super::{super::cyclopedia_frame, controls::Filter, *};
use bevy::text::EditableText;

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
    let mut preferences = owner.settings.preferences.clone();
    preferences.visible_panels.push("bosstiary".into());
    owner.settings.apply(preferences);
    let mut app = App::new();
    app.init_resource::<State>().insert_non_send(owner);
    let entity = app
        .world_mut()
        .spawn((
            Action {
                generation,
                kind: Kind::Request(Intent::HazardQuery),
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
    for shown in ["Confirmed boss", "Total Kills", "5", "Track", "1 / 1"] {
        assert!(texts.iter().any(|text| text == shown), "{shown}");
    }
    let mut goals: Vec<String> = app
        .world_mut()
        .query_filtered::<&HoverText, With<super::super::bestiary::bars::KillBar>>()
        .iter(app.world())
        .map(|text| text.0.trim().to_owned())
        .collect();
    goals.sort();
    assert_eq!(goals, ["5 / 10", "5 / 20", "5 / 5"]);
    let close = app
        .world_mut()
        .query_filtered::<Entity, With<cyclopedia_frame::Close>>()
        .single(app.world())?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .settings
            .preferences
            .panel_visible("bosstiary")
    );
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Shell>>()
            .iter(app.world())
            .count(),
        0
    );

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
    app.init_resource::<super::super::cyclopedia_navigation::CharmPage>()
        .init_resource::<super::super::cyclopedia_navigation::History>()
        .add_systems(Last, super::super::cyclopedia_navigation::update_history);
    install(&mut app);
    app.update();
    tab(&mut app, BossTab::Encounter)?;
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
    assert!(layers(&mut app, "bosstiary").is_ok());
    // The Bestiary is a tab of the same window, so it takes the place of the boss page.
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .charm_progression_open();
    for _ in 0..2 {
        app.update();
    }
    assert!(layers(&mut app, "bestiary").is_ok());
    assert!(layers(&mut app, "bosstiary").is_err());
    assert!(press(&mut app, Intent::HazardQuery).is_err());
    assert!(commands.try_recv().is_err());
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    for _ in 0..2 {
        app.update();
    }
    assert!(layers(&mut app, "bestiary").is_err());
    while let Ok(PlayCommand::Feature(read)) = commands.try_recv() {
        assert_eq!(read.kind, 133, "opening the page reads only its catalogue");
        outbox.bevy_bosstiary_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: page.encode().ok_or("catalogue")?,
        });
        app.update();
    }
    tab(&mut app, BossTab::Encounter)?;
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
pub(super) fn tab(app: &mut App, tab: BossTab) -> Result<(), Box<dyn std::error::Error>> {
    app.update();
    let entity = app
        .world_mut()
        .query::<(Entity, &TabButton)>()
        .iter(app.world())
        .find_map(|(id, button)| (button.1 == tab).then_some(id))
        .ok_or("missing tab")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    assert_eq!(app.world().non_send::<HostOwner>().boss_tab, tab);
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
/// Picks the boss with this name in one of the lists, as a press on its row does.
pub(super) fn pick(
    app: &mut App,
    list: usize,
    name: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    app.update();
    let index = (app.world().resource::<State>().rows[list].0.iter())
        .position(|row| row.name == name)
        .ok_or("boss in the list")?;
    let source = app
        .world_mut()
        .query::<(Entity, &BossList)>()
        .iter(app.world())
        .find_map(|(entity, shown)| (shown.0 == list).then_some(entity))
        .ok_or("boss list")?;
    app.world_mut().trigger(ValueChange {
        source,
        value: index,
        is_final: true,
    });
    Ok(())
}
/// Changes a check box as a click on it does.
fn check<C: Component>(
    app: &mut App,
    wanted: impl Fn(&C) -> bool,
    value: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    app.update();
    let source = app
        .world_mut()
        .query_filtered::<(Entity, &C), Without<InteractionDisabled>>()
        .iter(app.world())
        .find_map(|(entity, component)| wanted(component).then_some(entity))
        .ok_or("check box")?;
    app.world_mut().trigger(ValueChange {
        source,
        value,
        is_final: true,
    });
    app.update();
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
    tab(&mut app, BossTab::Encounter)?;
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
            progress: None,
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
    tab(&mut app, BossTab::Slots)?;
    // The first visit to the slots tab requests the server snapshot.
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 491 && Some(c.payload.clone()) == BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)).encode_for_panel())
    );
    outbox.bevy_bosstiary_result(&accepted(slots(["", ""]).encode().ok_or("slots")?));
    let text = window_text(&mut app);
    assert!(text.contains("Slot 1: Select Boss") && text.contains("Slot 2: Locked"));
    // Nothing is picked yet: the button does nothing.
    click(&mut app, Kind::Select(0))?;
    assert!(commands.try_recv().is_err());
    pick(&mut app, 0, "Confirmed boss")?;
    click(&mut app, Kind::Select(0))?;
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
    let text = window_text(&mut app);
    assert!(text.contains("Slot 1: Confirmed boss"));
    assert!(text.contains("Equipment loot bonus: 4%"));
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
    let toggle = |app: &mut App, key: &str| -> Result<(bool, bool), Box<dyn std::error::Error>> {
        app.update();
        app.world_mut()
            .query::<(
                &TrackToggle,
                Has<bevy::ui::Checked>,
                Has<InteractionDisabled>,
            )>()
            .iter(app.world())
            .find_map(|(toggle, checked, disabled)| {
                (toggle.key == key).then_some((checked, disabled))
            })
            .ok_or_else(|| "track box".into())
    };
    let ferumbras = |toggle: &TrackToggle| toggle.key == "oteryn:creature.ferumbras";
    // No kill of Morgaroth yet: the server would refuse, so the box is disabled.
    assert_eq!(
        toggle(&mut app, "oteryn:creature.morgaroth")?,
        (false, true)
    );
    assert_eq!(
        toggle(&mut app, "oteryn:creature.ferumbras")?,
        (false, false)
    );
    check(&mut app, ferumbras, true)?;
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
    assert_eq!(
        toggle(&mut app, "oteryn:creature.ferumbras")?,
        (true, false)
    );
    check(&mut app, ferumbras, false)?;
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
    // The refused change leaves the box checked.
    assert_eq!(
        toggle(&mut app, "oteryn:creature.ferumbras")?,
        (true, false)
    );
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
fn the_filters_stay_in_the_client_and_preserve_the_selected_boss()
-> Result<(), Box<dyn std::error::Error>> {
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
    let cards = |app: &mut App| {
        app.update();
        app.world_mut()
            .query::<&TrackToggle>()
            .iter(app.world())
            .map(|toggle| toggle.key.clone())
            .collect::<Vec<_>>()
    };
    let [ferumbras, morgaroth] = ["oteryn:creature.ferumbras", "oteryn:creature.morgaroth"];
    let shown = cards(&mut app);
    assert!(shown.iter().any(|key| key == ferumbras) && shown.iter().any(|key| key == morgaroth));
    check(
        &mut app,
        |filter: &Filter| *filter == Filter::Stage(0),
        false,
    )?;
    assert_eq!(cards(&mut app), [ferumbras]);
    check(
        &mut app,
        |filter: &Filter| *filter == Filter::Stage(0),
        true,
    )?;
    check(
        &mut app,
        |filter: &Filter| *filter == Filter::Type(0),
        false,
    )?;
    assert!(cards(&mut app).is_empty());
    assert!(window_text(&mut app).contains("No bosses match the filters."));
    check(&mut app, |filter: &Filter| *filter == Filter::Type(0), true)?;
    // The filters and the pages are the client's own: nothing was sent for them.
    assert!(commands.try_recv().is_err());

    tab(&mut app, BossTab::Encounter)?;
    pick(&mut app, SLOT_LISTS, "Morgaroth")?;
    pick(&mut app, SLOT_LISTS, "Ferumbras")?;
    tab(&mut app, BossTab::Catalogue)?;
    tab(&mut app, BossTab::Encounter)?;
    assert!(window_text(&mut app).contains("Selected boss: Ferumbras"));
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
fn opening_a_tracked_boss_turns_to_its_page_and_clears_the_search()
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
    assert!(commands.try_recv().is_ok());
    let mut page = two_boss_page();
    let example = page.entries[0].clone();
    page.entries.extend((0..12).map(|id| {
        let mut boss = example.clone();
        boss.key = format!("oteryn:creature.boss_{id:02}");
        boss.name = format!("Boss {id:02}");
        boss
    }));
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
    let search = |app: &mut App| -> Result<(Entity, String), Box<dyn std::error::Error>> {
        app.world_mut()
            .query_filtered::<(Entity, &EditableText), With<controls::BossSearch>>()
            .single(app.world())
            .map(|(entity, field)| (entity, field.value().to_string()))
            .map_err(|error| error.to_string().into())
    };
    let (source, _) = search(&mut app)?;
    app.world_mut().trigger(ValueChange {
        source,
        value: String::from("ferum"),
        is_final: false,
    });
    let text = window_text(&mut app);
    assert!(text.contains("1 / 1") && text.contains("Ferumbras") && !text.contains("Boss 00"));

    // Morgaroth has no kill, so it stands on the second page and no search finds it.
    let opened = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .is_some_and(|play| play.link.tracked_boss_open("oteryn:creature.morgaroth"));
    assert!(opened);
    let text = window_text(&mut app);
    assert!(text.contains("2 / 2"), "{text}");
    assert!(
        app.world_mut()
            .query::<&TrackToggle>()
            .iter(app.world())
            .any(|toggle| toggle.key == "oteryn:creature.morgaroth")
    );
    assert_eq!(search(&mut app)?.1, "");
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[path = "audit_cases.rs"]
mod audit_cases;

mod pity;

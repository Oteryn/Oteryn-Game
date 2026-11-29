use super::*;
use crate::{
    bevy_shell::owner::{ActivePlay, Phase},
    combat_input::{CombatCommand, PlayCommand},
    play::{PlayLink, PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, ui_widgets::Activate};
use oteryn_session::{
    ActorPosition, ActorVitals, EntityDetail, EntityKind, EntityRef, StepDirection,
    WorldSpatialEntity,
};
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn row(generation: u64) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        entity: EntityRef {
            identity: [2; 16],
            generation,
        },
        kind: EntityKind::Creature,
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 42,
        },
    }
}
type AppResult = Result<
    (
        App,
        tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        crate::play::Outbox,
    ),
    Box<dyn std::error::Error>,
>;
pub(super) fn app() -> AppResult {
    app_with(
        true,
        Some(ActorVitals {
            health: 42,
            max_health: 100,
            mana: 10,
            max_mana: 20,
            ..default()
        }),
    )
}
fn app_with_vitals(vitals: Option<ActorVitals>) -> AppResult {
    app_with(true, vitals)
}
fn app_with(overlay: bool, vitals: Option<ActorVitals>) -> AppResult {
    let (link, commands, outbox) = play_channel();
    outbox.bevy_hud_fixture(&[row(7)], vitals);
    Ok((
        hud_app(link, overlay).map_err(|error| error.to_string())?,
        commands,
        outbox,
    ))
}

fn hud_app(link: PlayLink, overlay: bool) -> Result<App, Box<dyn std::error::Error + Send + Sync>> {
    let mut app = App::new();
    app.insert_resource(DevOverlay(overlay));
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>();
    let mut host = HostOwner::new(None).map_err(|error| error.to_string())?;
    host.phase = Phase::Playing;
    host.play = Some(ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    app.insert_non_send(host);
    let mut entities = Vec::new();
    for _ in 0..11 {
        entities.push(app.world_mut().spawn(Node::default()).id());
    }
    app.insert_resource(super::super::GameRegions {
        vitals: entities[0],
        minimap: entities[1],
        equipment: entities[2],
        containers: entities[3],
        battle: entities[4],
        skills: entities[5],
        vip: entities[6],
        analyzers: entities[7],
        chat: entities[8],
        bars: entities[9],
        world: entities[10],
    });
    let mut sidebar = Vec::new();
    for _ in 0..7 {
        sidebar.push(app.world_mut().spawn(Node::default()).id());
    }
    app.insert_resource(super::super::Sidebar {
        left: sidebar[0],
        extra: sidebar[1],
        left_widgets: sidebar[3],
        extra_widgets: sidebar[4],
        right_widgets: sidebar[5],
        analytics: sidebar[6],
    });
    let status_bar = app.world_mut().spawn(Node::default()).id();
    app.insert_resource(super::super::StatusBar(status_bar));
    app.add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    Ok(app)
}
#[test]
fn battle_activate_reaches_real_command_owner_and_uses_server_vitals() -> TestResult {
    let (mut app, mut commands, _outbox) = app()?;
    let button = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.command, Command::Attack(_)).then_some(entity))
        .ok_or("attack row")?;
    app.world_mut().trigger(Activate { entity: button });
    assert!(
        matches!(commands.try_recv(),Ok(PlayCommand::Battle(CombatCommand::Attack(target))) if target==row(7).entity)
    );
    app.update();
    assert!(
        app.world().get::<HudAction>(button).is_some(),
        "pending updates retain the live target control"
    );
    let mut labels = app
        .world_mut()
        .query::<(&VitalLabel, &Text)>()
        .iter(app.world())
        .map(|(label, text)| (label.0, text.0.clone()))
        .collect::<Vec<_>>();
    labels.sort();
    // Tibia shows the current value only, not "42/100".
    assert_eq!(labels, [(false, "42".to_owned()), (true, "10".to_owned())]);
    Ok(())
}

#[test]
fn gameplay_hud_omits_obsolete_fight_modes() -> TestResult {
    let (mut app, _, _) = app()?;
    assert_obsolete_fight_modes_absent(&mut app);
    Ok(())
}

fn assert_obsolete_fight_modes_absent(app: &mut App) {
    let obsolete = ["combat-offensive", "combat-balanced", "combat-defensive"];
    let mut names = app.world_mut().query::<&Name>();
    assert!(
        names
            .iter(app.world())
            .all(|name| !obsolete.contains(&name.as_str())),
        "obsolete fight-mode controls are mounted in the gameplay HUD"
    );
}

pub(crate) struct C01Hud(App);

impl C01Hud {
    pub(crate) fn new(link: PlayLink) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self(hud_app(link, false)?))
    }

    pub(crate) fn link(&self) -> Result<&PlayLink, &'static str> {
        self.0
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .map(|play| &play.link)
            .ok_or("C01 HUD lost its admitted play link")
    }

    pub(crate) fn activate_chase(
        &mut self,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let app = &mut self.0;
        app.update();
        assert_obsolete_fight_modes_absent(app);
        let chase = app.world_mut()
            .query_filtered::<(Entity, &Name, &Node), (With<bevy::ui_widgets::Button>, Without<InteractionDisabled>)>()
            .iter(app.world())
            .find_map(|(entity, name, node)| {
                (name.as_str() == "combat-chase" && node.display != Display::None).then_some(entity)
            })
            .ok_or("C01 Chase button is not rendered and enabled")?;
        app.world_mut().trigger(Activate { entity: chase });
        Ok(())
    }
}
#[test]
fn stale_or_modal_battle_actions_do_not_reach_current_session() -> TestResult {
    let (mut app, mut commands, _outbox) = app()?;
    let button = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.command, Command::Attack(_)).then_some(entity))
        .ok_or("attack row")?;
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    app.world_mut().trigger(Activate { entity: button });
    assert!(commands.try_recv().is_err());
    app.world_mut().non_send_mut::<HostOwner>().cancel();
    app.world_mut()
        .get_mut::<HudAction>(button)
        .ok_or("action")?
        .command = Command::Attack(row(6).entity);
    app.world_mut().trigger(Activate { entity: button });
    assert!(commands.try_recv().is_err());
    {
        let mut action = app
            .world_mut()
            .get_mut::<HudAction>(button)
            .ok_or("action")?;
        action.command = Command::Attack(row(7).entity);
        action.generation = 999;
    }
    app.world_mut().trigger(Activate { entity: button });
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn absent_vitals_show_unknown_instead_of_claiming_full_health() -> TestResult {
    let (mut app, _commands, _outbox) = app_with_vitals(None)?;
    app.update();
    let labels = app
        .world_mut()
        .query::<(&VitalLabel, &Text)>()
        .iter(app.world())
        .map(|(_, text)| text.0.clone())
        .collect::<Vec<_>>();
    assert_eq!(labels, vec!["—", "—"]);
    for (_, node) in app
        .world_mut()
        .query::<(&VitalFill, &Node)>()
        .iter(app.world())
    {
        assert_eq!(node.width, percent(0.));
    }
    Ok(())
}

#[test]
fn analyser_selection_uses_retained_session_counters() -> TestResult {
    let (mut app, _commands, _outbox) = app()?;
    let button = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| {
            matches!(
                action.command,
                Command::Analyser(oteryn_client_ui::analyser::Tool::Damage)
            )
            .then_some(entity)
        })
        .ok_or("damage analyser selector")?;
    app.world_mut().trigger(Activate { entity: button });
    let host = app.world().non_send::<HostOwner>();
    let panel = host.play.as_ref().ok_or("play")?.link.analyser_panel();
    assert_eq!(panel.tool, oteryn_client_ui::analyser::Tool::Damage);
    assert_eq!(panel.kills, 23);
    Ok(())
}

#[test]
fn inventory_modal_blocks_prior_battle_focus_enter_and_direct_activation() -> TestResult {
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
    for keyboard in [true, false] {
        let (mut app, mut commands, _outbox) = app()?;
        app.add_plugins(bevy::ui_widgets::ButtonPlugin);
        super::super::modal::install(&mut app);
        let button = app
            .world_mut()
            .query::<(Entity, &HudAction)>()
            .iter(app.world())
            .find_map(|(entity, action)| {
                matches!(action.command, Command::Attack(_)).then_some(entity)
            })
            .ok_or("battle row")?;
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(button, FocusCause::Navigated);
        app.world_mut()
            .spawn((super::super::GameModal, Node::default(), GlobalZIndex(80)));
        if keyboard {
            let window = app.world_mut().spawn_empty().id();
            let key = KeyboardInput {
                key_code: KeyCode::Enter,
                logical_key: Key::Enter,
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            };
            app.world_mut()
                .trigger(FocusedInput::new(button, key, window));
            app.world_mut().flush();
        } else {
            app.world_mut().trigger(Activate { entity: button });
        }
        assert!(
            commands.try_recv().is_err(),
            "background battle input escaped the local modal fence"
        );
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
    }
    Ok(())
}

#[test]
fn activating_current_battle_target_stops_attacking() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_hud_target(row(7).entity);
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .battle_panel()
            .combat
            .and_then(|combat| combat.target),
        Some(row(7).entity)
    );
    let button = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.command, Command::Attack(_)).then_some(entity))
        .ok_or("battle target")?;
    app.world_mut().trigger(Activate { entity: button });
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Battle(CombatCommand::Stop)
    );
    Ok(())
}

#[test]
fn secondary_battle_click_opens_retained_creature_context() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    let (mut app, mut commands, outbox) = app()?;
    crate::play::PlayLink::bevy_items_fixture(&outbox, None, None, false, false);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?
        .with_entities(vec![row(7)])?;
    let entity = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.command, Command::Attack(_)).then_some(entity))
        .ok_or("battle row")?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Secondary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    assert!(app.world().non_send::<HostOwner>().dialogs.active());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn shift_battle_click_looks_without_attacking() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    let (mut app, mut commands, outbox) = app()?;
    crate::play::PlayLink::bevy_items_fixture(&outbox, None, None, false, false);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?
        .with_entities(vec![row(7)])?;
    app.init_resource::<ButtonInput<KeyCode>>();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ShiftLeft);
    let entity = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.command, Command::Attack(_)).then_some(entity))
        .ok_or("battle row")?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    assert!(
        matches!(commands.try_recv()?, PlayCommand::WorldContext(command)
        if command.action == oteryn_client_ui::world_interaction::menu::Action::Look)
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

include!("hud_projection_tests.rs");

#[test]
fn expert_mode_control_toggles_only_the_four_inventory_modes() -> TestResult {
    let (mut app, mut commands, _) = app()?;
    let find = |app: &mut App, name: &str| {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(e, n)| (n.as_str() == name).then_some(e))
            .ok_or("expert mode control")
    };
    let button = find(&mut app, "Show expert PvP controls")?;
    let group = find(&mut app, "Expert PvP controls")?;
    for expected in [Display::Grid, Display::None] {
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        assert_eq!(
            app.world()
                .get::<Node>(group)
                .ok_or("expert controls")?
                .display,
            expected
        );
    }
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn equipping_a_right_hand_weapon_refreshes_proficiency_from_status_bar() -> TestResult {
    equipped_hand_refreshes_proficiency(oteryn_session::item_movement::EquipmentSlot::RightHand)
}
#[test]
fn equipping_a_left_hand_weapon_refreshes_proficiency_from_status_bar() -> TestResult {
    equipped_hand_refreshes_proficiency(oteryn_session::item_movement::EquipmentSlot::LeftHand)
}
fn equipped_hand_refreshes_proficiency(
    slot: oteryn_session::item_movement::EquipmentSlot,
) -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_proficiency_initialize();
    let item = oteryn_session::ItemEntry {
        handle: 10.try_into()?,
        item_definition_ref: 42.try_into()?,
        appearance_id: 42,
        count: 1.try_into()?,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(oteryn_session::CharacterInventory {
            equipment: vec![oteryn_session::item_movement::EquippedItem { slot, item }],
            ..default()
        }),
        None,
        true,
        true,
    );
    app.update();
    let PlayCommand::Feature(request) = commands.try_recv()? else {
        return Err("expected proficiency catalogue request".into());
    };
    assert_eq!(request.capability, 195);
    app.update();
    assert!(commands.try_recv().is_err());
    use oteryn_client_runtime::weapon_proficiency::{
        ProficiencyCatalogueEntry, ProficiencyCatalogueLevel, ProficiencyCataloguePage,
    };
    let entry = ProficiencyCatalogueEntry {
        definition: 42,
        weapon: "sword".into(),
        name: "Sword".into(),
        experience: 90,
        thresholds: [100, 200, 300, 400, 500, 600, 700, 800, 900],
        levels: vec![ProficiencyCatalogueLevel {
            selected: None,
            perks: vec!["Damage".into()],
        }],
    };
    let expected = format!(
        "Proficiency {}%",
        oteryn_client_ui::weapon_proficiency::progress_percent(&entry)
    );
    let page = ProficiencyCataloguePage {
        offset: 0,
        total: 1,
        entries: vec![entry],
    };
    outbox.bevy_proficiency_result(&oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        status: oteryn_session::CommandStatus::Accepted,
        server_sequence: 1,
        payload: page.encode().ok_or("catalogue")?,
    });
    app.update();
    let label = |app: &mut App| -> Result<String, Box<dyn std::error::Error>> {
        Ok(app
            .world_mut()
            .query_filtered::<&Text, With<top_bar::WeaponText>>()
            .single(app.world())?
            .0
            .clone())
    };
    assert_eq!(label(&mut app)?, expected);
    let replacement = oteryn_session::ItemEntry {
        item_definition_ref: 43.try_into()?,
        handle: 11.try_into()?,
        ..item
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(oteryn_session::CharacterInventory {
            equipment: vec![oteryn_session::item_movement::EquippedItem {
                slot,
                item: replacement,
            }],
            ..default()
        }),
        None,
        true,
        true,
    );
    app.update();
    assert!(label(&mut app)?.is_empty());
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.capability == 195)
    );
    Ok(())
}

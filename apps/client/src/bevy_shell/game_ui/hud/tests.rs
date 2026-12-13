use super::*;
use crate::{
    bevy_shell::owner::{ActivePlay, Phase},
    combat_input::{CombatCommand, PlayCommand},
    play::{PlayView, play_channel},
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
pub(in crate::bevy_shell::game_ui) type AppResult = Result<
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
    let (mut app, commands, outbox) = unstarted_app(overlay, vitals)?;
    app.update();
    Ok((app, commands, outbox))
}
pub(in crate::bevy_shell::game_ui) fn unstarted_app(
    overlay: bool,
    vitals: Option<ActorVitals>,
) -> AppResult {
    let mut app = App::new();
    app.insert_resource(DevOverlay(overlay));
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>();
    let mut host = HostOwner::new(None)?;
    let (link, commands, outbox) = play_channel();
    outbox.bevy_hud_fixture(&[row(7)], vitals);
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
    Ok((app, commands, outbox))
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
fn follow_from_battle_row_while_look_is_pending() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    use oteryn_session::target_move::{
        CAPABILITY_TARGET_MOVE_V1, COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent,
        decode_target_move_intent,
    };

    let (mut app, mut commands, outbox) = unstarted_app(true, None)?;
    crate::bevy_shell::gameplay_dialogs::install(&mut app);
    outbox.bevy_target_walk_selected();
    crate::play::PlayLink::bevy_items_fixture(&outbox, None, None, false, false);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?
        .with_entities(vec![row(7)])?;
    app.init_resource::<ButtonInput<KeyCode>>();
    app.update();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ShiftLeft);
    let entity = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.command, Command::Attack(_)).then_some(entity))
        .ok_or("battle row")?;
    let click = |button| PointerClick {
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
        button,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    };
    app.world_mut().trigger(click(PointerButton::Primary));
    assert!(
        matches!(commands.try_recv()?, PlayCommand::WorldContext(command)
        if command.action == oteryn_client_ui::world_interaction::menu::Action::Look)
    );
    assert!(commands.try_recv().is_err());

    // The command has left the client queue, and its Look reply is still pending.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::ShiftLeft);
    app.world_mut().trigger(click(PointerButton::Secondary));
    app.update();
    let follow = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Follow").then_some(parent.parent()))
        .ok_or("missing Follow row with Look pending")?;
    app.world_mut().trigger(Activate { entity: follow });
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("expected follow command".into());
    };
    assert_eq!(command.capability, CAPABILITY_TARGET_MOVE_V1);
    assert_eq!(command.command_type, COMMAND_TYPE_TARGET_MOVE_INTENT);
    assert_eq!(
        decode_target_move_intent(&command.payload).map_err(|error| format!("{error:?}"))?,
        TargetMoveIntent::Follow(row(7).entity)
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
    let Some(request) = outbox.fixture_feature_command(commands.try_recv()?) else {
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
        outbox
            .fixture_feature_command(commands.try_recv()?)
            .is_some_and(|command| command.capability == 195)
    );
    Ok(())
}

fn primary_battle_click(app: &mut App, entity: Entity) {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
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
        hit: HitData::new(entity, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.world_mut().flush();
}

fn attack_control(app: &mut App, target: EntityRef) -> Option<Entity> {
    app.world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| {
            matches!(action.command, Command::Attack(id) if id == target).then_some(entity)
        })
}

#[test]
fn battle_rune_crosshair_uses_clicked_creature_and_disarms() -> TestResult {
    battle_rune_crosshair(false, RuneActivation::Ready)
}

#[test]
fn battle_rune_crosshair_uses_focused_player_on_enter_and_disarms() -> TestResult {
    battle_rune_crosshair(true, RuneActivation::Ready)
}

#[test]
fn battle_rune_crosshair_consumes_second_click_before_reply() -> TestResult {
    battle_rune_crosshair(false, RuneActivation::RepeatBeforeReply)
}

#[test]
fn battle_rune_crosshair_activates_rows_while_combat_pending() -> TestResult {
    for keyboard in [false, true] {
        battle_rune_crosshair(keyboard, RuneActivation::CombatPending)?;
    }
    Ok(())
}

#[test]
fn battle_rune_crosshair_sends_monster_use_with_on_wire() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for keyboard in [false, true] {
                battle_rune_crosshair(keyboard, RuneActivation::MonsterWire)
                    .map_err(|error| error.to_string())?;
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| "Battle List wire test panicked")?
        .map_err(Into::into)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RuneActivation {
    Ready,
    RepeatBeforeReply,
    CombatPending,
    MonsterWire,
}

fn battle_rune_crosshair(keyboard: bool, scenario: RuneActivation) -> TestResult {
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
    use oteryn_client_runtime::world_interaction::{Action, Command, Selection, Target};
    use oteryn_client_ui::world_interaction::menu::Menu;
    use oteryn_session::{CharacterInventory, ItemEntry};

    let (mut app, mut commands, outbox) = app()?;
    let mut target = row(7);
    if keyboard && scenario != RuneActivation::MonsterWire {
        target.kind = EntityKind::Player;
    }
    outbox.bevy_hud_fixture(&[target], None);
    let rune = ItemEntry {
        appearance_id: 3160,
        handle: 12.try_into()?,
        item_definition_ref: 3160.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            entries: vec![rune],
            ..default()
        }),
        None,
        false,
        false,
    );
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        play.view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?
            .with_entities(vec![target])?;
        if scenario == RuneActivation::CombatPending {
            play.link
                .battle_request(oteryn_client_ui::battle::Action::Fight(
                    FightMode::Defensive,
                ));
            assert!(matches!(
                commands.try_recv()?,
                PlayCommand::Battle(CombatCommand::Modes(_))
            ));
            assert!(play.link.battle_panel().pending);
        }
        let menu = Menu::new(Target::Item(rune.handle), true, false).with_targeting(true);
        assert!(
            play.view
                .world_context_choose(&play.link, &menu, Action::UseRune)
        );
        assert!(play.link.use_with_armed());
    }

    app.update();
    let entity = attack_control(&mut app, target.entity).ok_or("battle row")?;
    if keyboard {
        let world = app.world_mut();
        world.init_resource::<InputFocus>();
        world
            .resource_mut::<InputFocus>()
            .set(entity, FocusCause::Navigated);
        let focused = world.resource::<InputFocus>().get().ok_or("focused row")?;
        let window = world.spawn_empty().id();
        world.trigger(FocusedInput::new(
            focused,
            KeyboardInput {
                key_code: KeyCode::Enter,
                logical_key: Key::Enter,
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            },
            window,
        ));
        world.flush();
    } else {
        primary_battle_click(&mut app, entity);
    }

    if scenario == RuneActivation::MonsterWire {
        let PlayCommand::WorldContext(command) = commands.try_recv()? else {
            return Err("armed Battle List row did not queue a world interaction".into());
        };
        assert!(commands.try_recv().is_err(), "no additional attack command");
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(assert_battle_rune_wire(&command, rune, target));
    }

    let expected = Command {
        action: Action::UseOn(rune.handle),
        target: Target::Creature(target.entity),
        selection: Some(Selection {
            position: target.position,
            binding: None,
        }),
    };
    assert!(
        matches!(commands.try_recv()?, PlayCommand::WorldContext(command) if command == expected),
        "armed Battle List activation must emit use-on for the exact row"
    );
    assert!(commands.try_recv().is_err(), "no additional attack command");
    {
        let host = app.world().non_send::<HostOwner>();
        assert!(!host.play.as_ref().ok_or("play")?.link.use_with_armed());
    }
    if scenario == RuneActivation::RepeatBeforeReply {
        primary_battle_click(&mut app, entity);
        assert!(
            matches!(
                commands.try_recv(),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty)
            ),
            "a second row click while the rune use awaits its reply must send no command"
        );
    }
    Ok(())
}

async fn assert_battle_rune_wire(
    command: &oteryn_client_runtime::world_interaction::Command,
    rune: oteryn_session::ItemEntry,
    target: WorldSpatialEntity,
) -> TestResult {
    use oteryn_session::{
        Admission, Session, SessionError, read_frame, test_support::wire, write_frame,
    };
    use std::time::Duration;
    use wire::{
        DomainSnapshot, item_view, world_object, world_spatial, world_spatial_entities as spatial,
    };

    const CAPS: &[u32] = &[
        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        world_object::CAPABILITY_ITEM_USE_V1,
    ];
    let id = [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1];
    let own = WorldSpatialEntity {
        entity: EntityRef {
            identity: id,
            generation: 1,
        },
        kind: EntityKind::Player,
        position: ActorPosition {
            x: 100,
            ..target.position
        },
        ..target
    };
    let entities =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: own.position,
            own_identity: id,
            entities: vec![own, target],
        })
        .map_err(SessionError::WorldSpatial)?;
    let inventory = item_view::encode_character_inventory(&item_view::CharacterInventory {
        main_backpack: Some(item_view::ItemEntry {
            appearance_id: 0,
            handle: std::num::NonZeroU64::MIN,
            item_definition_ref: std::num::NonZeroU32::MIN,
            ..rune
        }),
        entries: vec![rune],
        ..default()
    })
    .map_err(SessionError::ItemView)?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let server = async {
        read_frame(&mut peer).await?;
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id)?,
            world_id: wire::WorldId::decode(&id)?,
            channel_id: wire::ChannelId::decode(&id)?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?;
        write_frame(&mut peer, &accepted).await?;
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            0,
            &[
                DomainSnapshot {
                    domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    revision: 1,
                    snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    payload: &entities,
                },
                DomainSnapshot {
                    domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                    revision: 1,
                    snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    payload: &[],
                },
                DomainSnapshot {
                    domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    revision: 1,
                    snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                    payload: &inventory,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }

        let frame = read_frame(&mut peer).await?;
        let sent = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(sent.command_id, 1);
        assert_eq!(sent.command_type, world_object::COMMAND_TYPE_USE_INTENT);
        let intent = world_object::decode_use_intent_target(CAPS, sent.payload)
            .map_err(SessionError::WorldObject)?;
        assert_eq!(
            intent,
            world_object::UseIntent {
                target: world_object::UseTarget::Item(rune.handle),
                use_with: Some(target.entity),
                use_with_map_item: None,
                use_with_position: None,
            }
        );
        let result = world_object::encode_use_result(world_object::UseDisposition::Committed)
            .map_err(SessionError::WorldObject)?;
        let reply = wire::encode_command_result(1, 1, 1, wire::CommandStatus::Accepted, &result)?;
        write_frame(&mut peer, &reply).await?;
        TestResult::Ok(())
    };
    let client = async {
        let mut session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id)?,
                admission_material: b"battle-rune-test",
                client_build_id: "battle-rune-test",
                supported_capabilities: CAPS,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        let feedback =
            oteryn_client_runtime::world_interaction::send(&mut session, command).await?;
        assert_eq!(feedback, "Use with: completed");
        TestResult::Ok(())
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::try_join!(client, server)
    })
    .await??;
    Ok(())
}

#[test]
fn battle_unarmed_primary_click_toggles_attack() -> TestResult {
    let target = row(7).entity;
    for attacking in [false, true] {
        let (mut app, mut commands, outbox) = app()?;
        if attacking {
            outbox.bevy_hud_target(target);
        }
        let entity = attack_control(&mut app, target).ok_or("battle row")?;
        primary_battle_click(&mut app, entity);
        match commands.try_recv()? {
            PlayCommand::Battle(CombatCommand::Attack(id)) => assert!(!attacking && id == target),
            PlayCommand::Battle(CombatCommand::Stop) => assert!(attacking),
            _ => return Err("expected attack toggle".into()),
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn battle_header_hides_npcs_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-npcs", 0, |list| list.hide_npcs = true)
}

#[test]
fn battle_header_hides_non_skulled_players_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-non-skull", 1, |list| {
        list.hide_non_skull = true
    })
}

#[test]
fn battle_header_hides_party_members_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-party", 2, |list| list.hide_party = true)
}

#[test]
fn battle_header_hides_guild_members_using_editor_preference() -> TestResult {
    use crate::play::feature_0017_attack::view::GuildFilter;
    battle_header_filter("battle-filter-guild", 3, |list| {
        list.guild = GuildFilter::OutsideGuild
    })
}

#[test]
fn battle_header_hide_guild_keeps_players_with_unknown_membership() -> TestResult {
    let player = WorldSpatialEntity {
        kind: EntityKind::Player,
        ..row(7)
    };
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_hud_fixture(&[player], None);
    app.update();
    assert!(attack_control(&mut app, player.entity).is_some());

    let button = app
        .world_mut()
        .query::<(Entity, &Name, &HudAction)>()
        .iter(app.world())
        .find_map(|(id, name, action)| {
            (name.as_str() == "battle-filter-guild"
                && matches!(action.command, Command::BattleFilter(_)))
            .then_some(id)
        })
        .ok_or("guild filter")?;
    app.world_mut().trigger(Activate { entity: button });
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let host = &mut *host;
        host.settings
            .sync_battle_lists(&host.play.as_ref().ok_or("play")?.link);
    }
    app.update();
    assert!(
        attack_control(&mut app, player.entity).is_some(),
        "the quick filter must keep players whose guild membership is unavailable"
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn battle_header_hides_summons_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-summons", 4, |list| list.hide_summons = true)
}

#[test]
fn battle_header_hides_knights_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-knight", 3, |list| {
        list.hidden_vocations.insert(4);
    })
}

fn battle_header_filter(
    key: &str,
    hidden: usize,
    configure: impl FnOnce(&mut crate::play::feature_0017_attack::view::BattleListPreferences),
) -> TestResult {
    use crate::play::feature_0017_attack::view::BattleListPreferences;

    let actor = |id, kind| WorldSpatialEntity {
        entity: EntityRef {
            identity: [id; 16],
            generation: 7,
        },
        kind,
        ..row(7)
    };
    let rows = [
        actor(1, EntityKind::Npc),
        actor(2, EntityKind::Player),
        actor(3, EntityKind::Player),
        actor(4, EntityKind::Player),
        actor(5, EntityKind::Creature),
        actor(6, EntityKind::Player),
    ];
    let [_, non_skull, party, guild, summon, unknown_guild] = rows.map(|row| row.entity);
    let baseline = BattleListPreferences::default();
    let mut expected = baseline.clone();
    configure(&mut expected);

    let (mut app, _, outbox) = app()?;
    outbox.bevy_hud_fixture(&rows, None);
    outbox.bevy_battle_filter_facts(&rows, non_skull, party, guild, summon, unknown_guild);
    app.update();

    for enabled in [true, false] {
        let button = app
            .world_mut()
            .query::<(Entity, &Name, &HudAction)>()
            .iter(app.world())
            .find_map(|(id, name, action)| {
                (name.as_str() == key && matches!(action.command, Command::BattleFilter(_)))
                    .then_some(id)
            })
            .ok_or_else(|| format!("missing header filter {key}"))?;
        app.world_mut().trigger(Activate { entity: button });
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let host = &mut *host;
            let link = &host.play.as_ref().ok_or("play")?.link;
            let wanted = if enabled { &expected } else { &baseline };
            assert_eq!(&host.settings.preferences.battle_lists[0], wanted, "{key}");
            host.settings.sync_battle_lists(link);
            assert_eq!(&link.battle_list_preferences()[0], wanted, "{key}");
        }
        app.update();
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(
                attack_control(&mut app, row.entity).is_none(),
                enabled && index == hidden,
                "{key} changed visibility of row {index}"
            );
        }
    }
    Ok(())
}

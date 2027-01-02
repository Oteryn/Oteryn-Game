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
#[path = "tests/battle_rune_wire.rs"]
mod battle_rune_wire;

#[path = "tests/batch10_battle_row_and_stop.rs"]
mod batch10_battle_row_and_stop;

#[path = "tests/batch9_merged_numbers_wire.rs"]
mod batch9_merged_numbers_wire;

#[path = "tests/battle_clicks.rs"]
mod battle_clicks;

#[path = "tests/combat_pointer.rs"]
mod combat_pointer;

#[path = "tests/pvp_pointer.rs"]
mod pvp_pointer;

#[path = "tests/combat_numbers_wire.rs"]
mod combat_numbers_wire;

#[path = "tests/vitals_wire.rs"]
mod vitals_wire;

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
    for _ in 0..9 {
        sidebar.push(app.world_mut().spawn(Node::default()).id());
    }
    app.insert_resource(super::super::Sidebar {
        left: sidebar[0],
        left_inner: sidebar[7],
        extra: sidebar[1],
        left_widgets: sidebar[3],
        left_inner_widgets: sidebar[8],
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

#[cfg(feature = "live-ui")]
#[test]
fn offline_preview_fills_both_bars_only_while_active() -> TestResult {
    use crate::bevy_shell::preview_mode::Preview;
    let (mut app, _commands, _outbox) = app_with_vitals(None)?;
    app.insert_resource(Preview);
    app.update();
    let mut values = [String::new(), String::new()];
    for (label, text) in app
        .world_mut()
        .query::<(&VitalLabel, &Text)>()
        .iter(app.world())
    {
        values[usize::from(label.0)] = text.0.clone();
    }
    assert_eq!(values, ["155", "60"]);
    let mut fills = app.world_mut().query::<(&VitalFill, &Node)>();
    assert_eq!(fills.iter(app.world()).count(), 2);
    assert!(
        fills
            .iter(app.world())
            .all(|(_, node)| node.width == percent(100.))
    );
    app.world_mut().remove_resource::<Preview>();
    app.update();
    assert!(
        fills
            .iter(app.world())
            .all(|(_, node)| node.width == percent(0.))
    );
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
fn classic_vitals_have_separate_fill_gradients_and_an_outlined_empty_track() -> TestResult {
    let (mut app, _commands, _outbox) = app()?;
    let mut fills = app
        .world_mut()
        .query::<(&VitalFill, &ChildOf, &BackgroundGradient)>();
    let world = app.world();
    let mut ramps = [None, None];
    for (fill, parent, ramp) in fills.iter(world) {
        let track = parent.parent();
        assert!(world.get::<BackgroundGradient>(track).is_some());
        assert!(world.get::<BorderColor>(track).is_some());
        assert_eq!(
            world.get::<Node>(track).ok_or("vital track")?.border,
            UiRect::all(px(1.))
        );
        ramps[usize::from(fill.0)] = Some(ramp);
    }
    let [Some(hp), Some(mp)] = ramps else {
        return Err("missing vital ramp".into());
    };
    assert_ne!(hp, mp);
    Ok(())
}

#[test]
fn analytics_selector_is_one_full_width_column_in_reference_order() -> TestResult {
    use oteryn_client_ui::analyser::Tool;
    let (mut app, _commands, _outbox) = app()?;
    let first = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| {
            matches!(action.command, Command::Analyser(Tool::Session)).then_some(entity)
        })
        .ok_or("hunting session selector")?;
    let column = app.world().get::<ChildOf>(first).ok_or("column")?.parent();
    assert_eq!(
        app.world()
            .get::<Node>(column)
            .ok_or("column")?
            .flex_direction,
        FlexDirection::Column
    );
    let mut order = Vec::new();
    for button in app.world().get::<Children>(column).ok_or("buttons")? {
        assert_eq!(
            app.world().get::<Node>(*button).ok_or("button")?.width,
            percent(100.)
        );
        let action = app.world().get::<HudAction>(*button).ok_or("action")?;
        match action.command {
            Command::Analyser(tool) => order.push(tool),
            _ => return Err("only analyser selectors belong in the column".into()),
        }
    }
    assert_eq!(order.len(), Tool::ALL.len());
    assert_eq!(
        order[..9],
        [
            Tool::Session,
            Tool::Loot,
            Tool::Supplies,
            Tool::Impact,
            Tool::Input,
            Tool::Experience,
            Tool::LootTracker,
            Tool::Party,
            Tool::Bosses,
        ]
    );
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
        PlayCommand::StopAttacking(row(7).entity)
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
fn combat_column_follows_the_reference_order() -> TestResult {
    let (mut app, _, _) = app()?;
    let column = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "Combat controls").then_some(entity))
        .ok_or("combat column")?;
    let parts: Vec<Entity> = app
        .world()
        .get::<Children>(column)
        .ok_or("combat parts")?
        .iter()
        .collect();
    let [modes, secure, pvp, stop] = parts[..] else {
        return Err("stance columns, secure mode, PvP modes and Stop".into());
    };
    let command = |entity: Entity| {
        app.world()
            .get::<HudAction>(entity)
            .map(|action| action.command)
    };
    let node = |id| app.world().get::<Node>(id).ok_or("combat node");
    assert_eq!(node(column)?.width, px(44.));
    assert_eq!(node(column)?.right, px(5.));
    assert_eq!(node(column)?.top, px(1.));
    assert_eq!(node(column)?.height, px(157.));
    assert_eq!(node(column)?.row_gap, px(3.));
    assert_eq!(node(modes)?.row_gap, px(3.));
    assert_eq!(node(modes)?.justify_content, JustifyContent::End);
    assert_eq!(node(pvp)?.row_gap, px(1.));
    assert_eq!(node(pvp)?.margin.top, px(1.));
    for grid in [modes, pvp] {
        assert_eq!(node(grid)?.column_gap, px(3.));
    }
    assert_eq!(node(secure)?.height, px(21.));
    assert_eq!(node(stop)?.height, px(13.));
    assert!(matches!(command(secure), Some(Command::Secure(_))));
    assert!(matches!(command(stop), Some(Command::Stop)));
    let commands_in = |grid: Entity| -> Vec<Command> {
        app.world()
            .get::<Children>(grid)
            .into_iter()
            .flatten()
            .filter_map(|child| command(*child))
            .collect()
    };
    assert!(matches!(
        commands_in(modes)[..],
        [
            Command::Chase(ChaseMode::Stand),
            Command::Chase(ChaseMode::Chase),
            Command::ToggleExpert,
            Command::Fight(FightMode::Offensive),
            Command::Fight(FightMode::Balanced),
            Command::Fight(FightMode::Defensive),
        ]
    ));
    // The hidden expert toggle keeps its cell, so the fight modes stay in the right column.
    let cells: Vec<_> = app
        .world()
        .get::<Children>(modes)
        .ok_or("postures")?
        .iter()
        .filter_map(|child| app.world().get::<Node>(child))
        .map(|node| (node.grid_column, node.grid_row))
        .collect();
    let expected: Vec<_> = (1..=2)
        .flat_map(|column| (1..=3).map(move |row| (column, row)))
        .map(|(column, row)| (GridPlacement::start(column), GridPlacement::start(row)))
        .collect();
    assert_eq!(cells, expected);
    // Column by column: dove over yellow hand, white hand over red fist.
    assert!(matches!(
        commands_in(pvp)[..],
        [
            Command::Expert(0),
            Command::Expert(2),
            Command::Expert(1),
            Command::Expert(3),
        ]
    ));
    Ok(())
}

#[cfg(feature = "live-ui")]
#[test]
fn offline_filters_reflow_without_losing_actions() -> TestResult {
    use crate::bevy_shell::preview_mode::Preview;
    let (mut app, _, _) = app()?;
    let filters = |app: &mut App| {
        app.world_mut()
            .query::<(&Name, &HudAction, &ChildOf)>()
            .iter(app.world())
            .filter_map(|(name, action, parent)| match action.command {
                Command::BattleFilter(_) => Some((name.as_str().to_owned(), parent.parent())),
                _ => None,
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(filters(&mut app).len(), 12);
    app.insert_resource(Preview);
    app.update();
    let visible = filters(&mut app);
    assert_eq!(visible.len(), 11);
    assert!(!visible.contains_key("battle-filter-monk"));
    let first = visible.get("battle-filter-players").ok_or("players")?;
    let second = visible.get("battle-filter-npcs").ok_or("npcs")?;
    assert_ne!(first, second);
    assert_eq!(visible.get("battle-filter-summons"), Some(first));
    assert_eq!(visible.get("battle-filter-guild"), Some(second));
    app.world_mut().remove_resource::<Preview>();
    app.update();
    assert_eq!(filters(&mut app).len(), 12);
    Ok(())
}

#[cfg(feature = "live-ui")]
#[test]
fn offline_combat_expander_shows_disabled_pvp_controls() -> TestResult {
    use crate::bevy_shell::preview_mode::Preview;
    let (mut app, mut commands, _) = app()?;
    app.insert_resource(Preview);
    app.update();
    let mut toggle = None;
    let mut disabled = 0;
    for (entity, action, node, blocked) in app
        .world_mut()
        .query::<(Entity, &HudAction, &Node, Has<InteractionDisabled>)>()
        .iter(app.world())
    {
        match action.command {
            Command::ToggleExpert => {
                assert_eq!(node.display, Display::Flex);
                assert!(!blocked);
                toggle = Some(entity);
            }
            Command::Secure(_) | Command::Expert(_) => {
                assert_eq!(node.display, Display::Flex);
                assert!(blocked);
                disabled += 1;
            }
            _ => {}
        }
    }
    assert_eq!(disabled, 5);
    let entity = toggle.ok_or("expert toggle")?;
    let mut group = app
        .world_mut()
        .query_filtered::<&Node, With<ExpertControls>>();
    for display in [Display::Grid, Display::None] {
        app.world_mut().trigger(Activate { entity });
        app.update();
        assert_eq!(group.single(app.world())?.display, display);
    }
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn unsupported_expert_mode_cannot_open_an_empty_grid() -> TestResult {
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
    assert_eq!(
        app.world().get::<Node>(button).ok_or("toggle")?.display,
        Display::None
    );
    for _ in 0..2 {
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        assert_eq!(
            app.world()
                .get::<Node>(group)
                .ok_or("expert controls")?
                .display,
            Display::None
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
            PlayCommand::StopAttacking(id) => assert!(attacking && id == target),
            _ => return Err("expected attack toggle".into()),
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn classic_bars_precede_inventory_and_respect_sidebar_inset() -> TestResult {
    let (mut app, _, _) = unstarted_app(false, None)?;
    let equipment = app
        .world()
        .resource::<super::super::GameRegions>()
        .equipment;
    let parent = app
        .world_mut()
        .spawn(Node::default())
        .add_child(equipment)
        .id();
    app.update();
    let world = app.world_mut();
    let (bars, node) = world
        .query_filtered::<(Entity, &Node), With<layout::VitalsGrid>>()
        .single(world)?;
    assert_eq!(node.height, px(32.));
    assert_eq!(node.padding.left, px(6.));
    assert_eq!(
        world.get::<Node>(equipment).ok_or("inventory")?.min_height,
        px(158.)
    );
    let siblings = world.get::<Children>(parent).ok_or("sidebar")?;
    assert_eq!(siblings[0], bars);
    assert_eq!(siblings[1], equipment);
    Ok(())
}

#[test]
fn compact_inventory_reflows_without_replacing_controls() -> TestResult {
    let (mut app, _, _) = app()?;
    let root = app
        .world()
        .resource::<super::super::GameRegions>()
        .equipment;
    let world = app.world_mut();
    let stop = world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(id, action)| matches!(action.command, Command::Stop).then_some(id))
        .ok_or("stop")?;
    for (small, height, position) in [
        (true, 62., PositionType::Absolute),
        (false, 158., PositionType::Relative),
    ] {
        app.world_mut().resource_mut::<EquipmentWidget>().minimised = small;
        app.update();
        assert_eq!(
            app.world().get::<Node>(root).ok_or("inventory")?.min_height,
            px(height)
        );
        let button = app.world().get::<Node>(stop).ok_or("stop retained")?;
        assert_eq!(button.position_type, position);
        assert_eq!(button.height, px(13.));
    }
    Ok(())
}

#[path = "tests/batch11_filters.rs"]
mod batch11_filters;
#[path = "tests/batch11_sorting.rs"]
mod batch11_sorting;
#[path = "tests/batch18_status_bar.rs"]
mod batch18_status_bar;
#[path = "tests/batch18_two_lists.rs"]
mod batch18_two_lists;
#[path = "tests/batch30_battle_lists.rs"]
mod batch30_battle_lists;
#[path = "tests/battle_filters.rs"]
mod battle_filters;
#[path = "tests/battle_menu.rs"]
mod battle_menu;
#[path = "tests/battle_windows.rs"]
mod battle_windows;
#[path = "tests/status_bar_menu.rs"]
mod status_bar_menu;

#[path = "tests/battle_rune.rs"]
mod battle_rune;

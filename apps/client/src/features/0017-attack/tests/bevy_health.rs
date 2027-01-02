use super::*;
use oteryn_session::{ActorPosition, EntityDetail, EntityKind, StepDirection};

#[test]
fn review_battle_icon_actor_health_draws_and_refreshes_the_same_bar()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _, outbox) = super::super::tests::app()?;
    let mut retained = None;
    let mut widths = Vec::new();
    let mut colors = Vec::new();
    for hp in [75, 20] {
        outbox.bevy_hud_fixture(
            &[WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Creature,
                entity: EntityRef {
                    identity: [2; 16],
                    generation: 8,
                },
                position: ActorPosition {
                    x: 101,
                    y: 100,
                    floor: 7,
                },
                detail: EntityDetail::ActorWithIcons {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: hp,
                    icons: Default::default(),
                },
            }],
            None,
        );
        app.update();
        let mut fills = app
            .world_mut()
            .query_filtered::<(Entity, &Node, &BackgroundColor), With<HealthFill>>();
        let (bar, node, color) = fills.single(app.world())?;
        widths.push(node.width);
        colors.push(color.0);
        assert_eq!(*retained.get_or_insert(bar), bar);
    }
    assert_eq!(widths, [percent(75.), percent(20.)]);
    assert_eq!(
        colors,
        [75, 20].map(|hp| crate::bevy_shell::health_circle::health_colour(hp, 100))
    );
    Ok(())
}

/// `BattleListSubMenu` has no filter or target entries: the filters fold with the header's own
/// button, and `input::hits::tests::battle_keys` covers the keys for the next and previous target.
#[test]
fn battle_menu_holds_the_orders_and_the_header_collapses_filters()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0017_attack::view::BattleSort;
    let (mut app, _, _) = super::super::tests::app()?;
    let find = |app: &mut App, wanted: fn(&Command) -> bool| {
        app.world_mut()
            .query::<(Entity, &HudAction)>()
            .iter(app.world())
            .find_map(|(entity, action)| wanted(&action.command).then_some(entity))
    };
    let menu = find(&mut app, |command| matches!(command, Command::BattleMenu)).ok_or("menu")?;
    app.world_mut().trigger(Activate { entity: menu });
    app.update();
    assert!(
        find(&mut app, |command| matches!(
            command,
            Command::BattleToggleFilters
        ))
        .is_none(),
        "the menu does not repeat the header's button"
    );
    let by_distance = find(&mut app, |command| {
        matches!(command, Command::BattleSort(BattleSort::DistanceAscending))
    })
    .ok_or("order by distance")?;
    app.world_mut().trigger(Activate {
        entity: by_distance,
    });
    app.update();
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let mut preferences = host.settings.preferences.clone();
        assert_eq!(
            preferences.battle_lists[0].sort,
            BattleSort::DistanceAscending
        );
        preferences.battle_lists[0].filters_collapsed = true;
        host.settings.apply(preferences);
    }
    app.update();
    assert!(
        find(&mut app, |command| matches!(
            command,
            Command::BattleFilter(_)
        ))
        .is_none(),
        "collapsed filters are gone"
    );
    Ok(())
}

#[test]
fn primary_and_secondary_battle_lists_show_their_live_rows_together()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _, _) = super::super::tests::app()?;
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let mut lists = host.settings.preferences.battle_lists.clone();
        let mut secondary = lists[0].clone();
        secondary.name = "Hunt".to_owned();
        lists.push(secondary);
        host.settings.preferences.battle_lists.clone_from(&lists);
        host.play
            .as_ref()
            .ok_or("play")?
            .link
            .sync_battle_lists(&mut lists, 0);
    }
    // This harness has no windows, so the second list gets its page here.
    let rows = app.world_mut().spawn(Node::default()).id();
    app.world_mut()
        .spawn(crate::bevy_shell::game_ui::hud_panes::BattlePage { list: 1, rows });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&HealthFill>()
            .iter(app.world())
            .count(),
        2
    );
    Ok(())
}

#[test]
fn battle_rows_show_skull_and_emblem_and_hover_marks_the_actor()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _, outbox) = super::super::tests::app()?;
    let row = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(e, a)| {
            if let Command::Attack(target) = a.command {
                Some((e, target))
            } else {
                None
            }
        })
        .ok_or("attack row")?;
    outbox.battle_marks_fixture(row.1);
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "tick")?;
    }
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            // The closed blessings window has a paragraph on skulls.
            .filter(|t| !t.0.contains("blessings"))
            .all(|t| !t.0.contains("skull") && !t.0.contains("Enemy")),
        "the marks are pictures and no words"
    );
    let entry = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(e, a)| matches!(a.command, Command::Attack(_)).then_some(e))
        .ok_or("marked row")?;
    app.world_mut()
        .entity_mut(entry)
        .insert(bevy::picking::hover::Hovered(true));
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&Name>()
            .iter(app.world())
            .filter(|n| n.as_str() == "Battle hover border")
            .count(),
        4
    );
    let mut strips = app
        .world_mut()
        .query_filtered::<(&Name, &Transform), (With<Mesh2d>, Without<Sprite>)>();
    let strips: Vec<_> = strips
        .iter(app.world())
        .filter(|(name, _)| name.as_str() == "Battle hover border")
        .map(|(_, at)| (at.translation.truncate(), at.scale.truncate()))
        .collect();
    let [top, bottom, left, right] = strips.as_slice() else {
        return Err(format!("the frame has the sides {strips:?}").into());
    };
    assert!(top.0.y > bottom.0.y && left.0.x < right.0.x, "{strips:?}");
    assert!(top.1.x > top.1.y && left.1.y > left.1.x, "{strips:?}");
    let border_x = |app: &mut App| {
        app.world_mut()
            .query::<(&Name, &Transform)>()
            .iter(app.world())
            .filter(|(n, _)| n.as_str() == "Battle hover border")
            .map(|(_, transform)| transform.translation.x)
            .reduce(f32::min)
            .ok_or("border")
    };
    let before = border_x(&mut app)?;
    {
        use oteryn_session::{
            AppliedDelta, CommandStatus, StepDisposition, StepOutcome, WorldSpatialObservation,
        };
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner
            .play
            .as_mut()
            .ok_or("play")?
            .view
            .apply(&StepOutcome {
                step_wait_ms: 10000,
                command_id: 1,
                status: CommandStatus::Accepted,
                disposition: StepDisposition::Moved,
                result_server_sequence: 1,
                world_spatial_delta: Some(AppliedDelta {
                    server_sequence: 1,
                    base_revision: 0,
                    new_revision: 1,
                    value: WorldSpatialObservation {
                        content_generation: [0; 32],
                        actor_position: ActorPosition {
                            x: 101,
                            y: 100,
                            floor: 7,
                        },
                    },
                }),
                world_object_overlay_delta: None,
                gate_message_id: None,
            })?;
    }
    app.update();
    assert!(
        (border_x(&mut app)? - before).abs() < 5.,
        "world and border glide together"
    );
    Ok(())
}

#[test]
fn battle_portrait_reads_real_outfit_cells_from_the_scene_atlas()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::{game_ui::viewport::WorldViewport, scene};
    let (mut app, _, outbox) = super::super::tests::app()?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        let actor = play.link.battle_panel().rows[0];
        play.view
            .prime_icon_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        play.view
            .set_presentations(vec![oteryn_session::VisibleAppearance {
                entity: actor,
                look: Some(oteryn_session::Look::Outfit {
                    look_type: 128,
                    colours: [0; 4],
                    addons: 0,
                }),
                light: None,
                forge_stacks: None,
            }])?;
        outbox.bevy_hud_fixture(&[actor], None);
    }
    app.init_resource::<scene::SceneCache>()
        .init_resource::<WorldViewport>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .add_systems(Update, scene::project);
    app.world_mut()
        .spawn((Window::default(), bevy::window::PrimaryWindow));
    app.update();
    app.update();
    let atlas = app
        .world()
        .resource::<scene::SceneCache>()
        .atlas_image()
        .ok_or("world atlas")?
        .clone();
    assert!(
        app.world_mut()
            .query::<(&Name, &ImageNode)>()
            .iter(app.world())
            .any(|(n, i)| n.as_str() == "Battle portrait cell"
                && i.image == atlas
                && i.rect.is_some())
    );
    Ok(())
}

use super::*;
use crate::bevy_shell::owner::{ActivePlay, HostOwner};
use crate::play::{PlayView, play_channel};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
};

#[path = "tests/batch20_names_only.rs"]
mod batch20_names_only;
#[path = "tests/batch8_own_mana.rs"]
mod batch8_own_mana;
#[path = "tests/health_steps.rs"]
mod health_steps;
#[path = "tests/mana_shield.rs"]
mod mana_shield;
#[path = "tests/monk_rows.rs"]
mod monk_rows;

#[test]
fn otc_textmsg_bevy_health_bars_follow_visible_actors_and_settings()
-> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let name = oteryn_session::EntityDisplayName::new("Visible actor")
        .map_err(|error| format!("{error:?}"))?;
    let entity = |id, kind, floor, x| WorldSpatialEntity {
        motion: None,
        entity: EntityRef {
            identity: [id; 16],
            generation: 1,
        },
        kind,
        position: ActorPosition { x, y: 100, floor },
        display_name: Some(name),
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 60,
        },
    };
    let entities = vec![
        entity(1, EntityKind::Creature, 7, 100),
        entity(2, EntityKind::Player, 7, 101),
        entity(3, EntityKind::Npc, 7, 102),
        entity(4, EntityKind::Creature, 6, 100),
        entity(5, EntityKind::Creature, 7, 1000),
    ];
    view = view.with_entities(entities.clone())?;
    view.set_presentations(
        entities
            .into_iter()
            .map(|entity| oteryn_session::VisibleAppearance {
                entity,
                look: None,
                light: None,
                forge_stacks: None,
            })
            .collect(),
    )?;
    assert_eq!(view.scene().name_count(), 3);
    host.play = Some(ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host);
    install(&mut app);
    app.update();
    let health = |app: &App| {
        app.world()
            .resource::<Batch>()
            .drawn
            .iter()
            .filter(|s| !s.mana)
            .count()
    };
    let bars = app
        .world()
        .resource::<Batch>()
        .drawn
        .iter()
        .filter(|s| !s.mana)
        .collect::<Vec<_>>();
    assert_eq!(
        bars.len(),
        4,
        "NPC names remain visible without a combat gauge"
    );
    assert_eq!(
        bars.iter()
            .filter(|s| s.color == Color::srgb_u8(161, 161, 0))
            .count(),
        2
    );
    assert_eq!(bars[0].dimensions, Vec2::new(31., 4.));
    outbox.bevy_hud_fixture(
        &[],
        Some(oteryn_session::ActorVitals {
            health: 25,
            max_health: 100,
            mana: 25,
            max_mana: 50,
            ..Default::default()
        }),
    );
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "tick")?;
    }
    app.update();
    assert_eq!(health(&app), 6, "own vitals also produce a bar");
    for (player, others, expected) in [(true, false, 2), (false, true, 4), (true, true, 6)] {
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            host.settings.preferences.hud_bars = player;
            let mut saved = serde_json::to_value(&host.settings.preferences)?;
            saved["hud_other_health"] = others.into();
            host.settings.preferences = serde_json::from_value(saved)?;
        }
        app.update();
        assert_eq!(health(&app), expected);
    }
    assert!(
        app.world()
            .resource::<Batch>()
            .drawn
            .iter()
            .any(|s| s.mana && s.color == Color::srgb_u8(0, 0, 255) && s.size.x > 0.),
        "own mana draws a blue fill"
    );
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .creature_bars = false;
    app.update();
    assert_eq!(health(&app), 0);
    let remaining = &app.world().resource::<Batch>().drawn;
    assert_eq!(remaining[0].dimensions, Vec2::new(31., 4.));
    assert_eq!(remaining[1].dimensions.x, 14.5);
    Ok(())
}

#[test]
fn otc_textmsg_health_colour_thresholds() {
    for (percent, expected) in [
        (100, [0, 188, 0]),
        (93, [0, 188, 0]),
        (92, [80, 161, 80]),
        (61, [80, 161, 80]),
        (60, [161, 161, 0]),
        (31, [161, 161, 0]),
        (30, [191, 10, 10]),
        (9, [191, 10, 10]),
        (8, [145, 15, 15]),
        (4, [145, 15, 15]),
        (3, [133, 12, 12]),
        (0, [133, 12, 12]),
    ] {
        assert_eq!(super::health_rgb(percent), expected, "{percent}%");
    }
}

#[test]
fn reused_actor_id_after_reconnect_keeps_only_new_generation_marks_and_bar()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-186
    let (link, _commands, outbox) = play_channel();
    let actor = |generation, health| -> Result<WorldSpatialEntity, Box<dyn std::error::Error>> {
        Ok(WorldSpatialEntity {
            entity: EntityRef {
                identity: [7; 16],
                generation,
            },
            position: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            kind: EntityKind::Creature,
            motion: None,
            display_name: Some(
                oteryn_session::EntityDisplayName::new(if generation == 1 {
                    "Old actor"
                } else {
                    "New actor"
                })
                .map_err(|e| format!("{e:?}"))?,
            ),
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: generation as u32,
                health_percent: health,
            },
        })
    };
    let old = actor(1, 10)?;
    let new = actor(2, 90)?;
    outbox.battle_publish(None, Some(7), std::slice::from_ref(&old));
    outbox.battle_publish(None, Some(7), std::slice::from_ref(&new));
    outbox.battle_marks_fixture(old.entity);
    let rows = link.battle_panel().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entity, new.entity);
    assert_eq!(
        rows[0].display_name.as_ref().map(|name| name.as_str()),
        Some(Ok("New actor"))
    );
    assert!(matches!(
        rows[0].detail,
        EntityDetail::Actor {
            health_percent: 90,
            ..
        }
    ));
    Ok(())
}

#[test]
fn dying_monster_loses_its_label_and_bar_without_shifting_the_player_mana_vertices()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    let mut host = HostOwner::new(None)?;
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let mut creature = WorldSpatialEntity {
        motion: None,
        entity: EntityRef {
            identity: [8; 16],
            generation: 1,
        },
        kind: EntityKind::Creature,
        position: ActorPosition {
            x: 99,
            y: 99,
            floor: 7,
        },
        display_name: Some(
            oteryn_session::EntityDisplayName::new("Goblin")
                .map_err(|error| format!("{error:?}"))?,
        ),
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 65,
        },
    };
    outbox.bevy_hud_fixture(
        &[],
        Some(oteryn_session::ActorVitals {
            health: 100,
            max_health: 100,
            mana: 100,
            max_mana: 100,
            ..Default::default()
        }),
    );
    view.tick(&link).map_err(|_| "tick")?;
    host.play = Some(ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host);
    install(&mut app);
    let mut mana = None;
    for hp in [65, 0] {
        creature.detail = EntityDetail::ActorWithIcons {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: hp,
            icons: Default::default(),
        };
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let play = host.play.as_mut().ok_or("play")?;
            play.view
                .set_presentations(vec![oteryn_session::VisibleAppearance {
                    entity: creature,
                    look: None,
                    light: None,
                    forge_stacks: None,
                }])?;
            assert_eq!(play.view.scene().name_count(), usize::from(hp > 0));
        }
        app.update();
        use bevy::mesh::VertexAttributeValues;
        let batch = app.world().resource::<Batch>();
        let (id, handle) = batch.target.as_ref().ok_or("missing mesh")?;
        let mesh = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(handle)
            .ok_or("missing mesh data")?;
        let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return Err("missing positions".into());
        };
        let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            return Err("missing colors".into());
        };
        assert_eq!(pos.len(), if hp == 0 { 16 } else { 24 });
        assert_eq!(colors.len(), pos.len());
        let blue = [0., 0., 1., 1.];
        assert_eq!(colors.iter().filter(|c| **c == blue).count(), 4);
        let i = colors
            .iter()
            .position(|c| *c == blue)
            .ok_or("missing mana")?;
        assert_eq!(i, 12);
        assert!(pos[i][1] < pos[4][1]);
        assert_eq!(pos[i][0], pos[4][0]);
        let current = (*id, pos[i]);
        assert_eq!(*mana.get_or_insert(current), current);
    }
    Ok(())
}
#[test]
fn creature_bar_mesh_updates_for_light_only_changes_and_keeps_screen_position()
-> Result<(), Box<dyn std::error::Error>> {
    use bevy::mesh::VertexAttributeValues;
    use oteryn_renderer::lighting::PointLight;
    type Drawn = ([f32; 3], Vec<[f32; 4]>);
    let mut bar = Strip {
        corner: Vec2::new(-16., 3.),
        size: Vec2::new(32., 2.),
        at: Vec2::splat(16.),
        dimensions: Vec2::new(32., 2.),
        color: Color::srgb_u8(0, 0, 255),
        mana: true,
    };
    let draw = |light: &mut BarLight, strip: &Strip| -> Result<Drawn, &'static str> {
        let mut vertices = Vertices::default();
        light.emit(&mut vertices, strip);
        let mesh = vertices.mesh();
        let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            return Err("missing color");
        };
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return Err("missing position");
        };
        Ok((positions[0], colors.clone()))
    };
    let mut light = BarLight::default();
    let mut world = SceneLighting {
        ambient: [0; 3],
        world_tile_px: Some(32.),
        emissive_from: Some(0),
        sources: vec![PointLight {
            floor: 7,
            position: [16.; 2],
            radius: 64.,
            color: [255; 3],
        }],
        ..Default::default()
    };
    assert!(light.sync(&world));
    assert!(!light.sync(&world));
    let (position, lit) = draw(&mut light, &bar)?;
    assert_eq!(lit.len(), 16);
    assert!(lit[0][2] > lit[13][2] && lit[0][2] < 1.);
    assert_eq!(lit[0][3], 1.);
    bar.at.x += 32.;
    let (moved, darker) = draw(&mut light, &bar)?;
    assert_eq!(moved, position);
    assert!(darker[0][2] < lit[0][2]);
    world.sources[0].color = [255, 0, 0];
    assert!(light.sync(&world));
    assert!(
        draw(&mut light, &bar)?
            .1
            .iter()
            .all(|color| *color == [0., 0., 0., 1.])
    );
    world.ambient = [255; 3];
    assert!(light.sync(&world));
    assert_eq!(draw(&mut light, &bar)?.1, vec![[0., 0., 1., 1.]; 4]);
    bar.color = Color::srgb_u8(0, 188, 0);
    bar.mana = false;
    world.sources.clear();
    world.ambient = [128; 3];
    assert!(light.sync(&world));
    let (_, green) = draw(&mut light, &bar)?;
    assert_eq!(green.len(), 4);
    assert!(green[0][1] > 0. && green[0][1] < bar.color.to_linear().green);
    Ok(())
}

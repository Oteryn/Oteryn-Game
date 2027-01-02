use super::*;
use oteryn_renderer::{SpriteBatch, TileCoord, TileView};

#[path = "tests/batch19_options.rs"]
mod batch19_options;
#[path = "tests/batch21_weather.rs"]
mod batch21_weather;
#[path = "tests/palette.rs"]
mod palette;
#[path = "tests/roof.rs"]
mod roof;

type TestResult = Result<(), Box<dyn std::error::Error>>;

pub(super) fn bounds(
    sprite: &Sprite,
    transform: &Transform,
    map: WorldViewport,
    scale: f32,
) -> Rect {
    let center = map.origin.as_vec2()
        + map.size.as_vec2() * 0.5
        + Vec2::new(transform.translation.x, -transform.translation.y) * scale;
    Rect::from_center_size(center, sprite.custom_size.unwrap_or(Vec2::ZERO) * scale)
}

#[test]
fn displaced_first_tile_does_not_draw_in_noninteractive_letterbox() -> TestResult {
    let view = TileView::new(TileCoord::new(0, 0), 32, 2, 2)?;
    let atlas = AtlasImage::new(32, 1, 1, vec![255; 32 * 32 * 4])?;
    let mut batch = SpriteBatch::new();
    assert!(batch.push_offset(&view, &atlas, TileCoord::new(0, 0), 0, [-8, 0], 32)?);
    let quad = batch.instances().first().ok_or("quad")?;
    assert_eq!(quad.position, [-8., 0.]);
    let map = WorldViewport {
        origin: UVec2::new(100, 50),
        size: UVec2::new(128, 128),
    };
    let size = UVec2::new(64, 64);
    let offset = map.scene_offset(size);
    let rejected = map.origin.as_vec2() + offset + Vec2::new(-4., 16.);
    assert!(map.scene_point(rejected, size).is_none());
    let projected: Option<(Sprite, Transform)> = project_quad(
        quad,
        [1.; 4],
        7,
        &Handle::default(),
        &atlas,
        QuadViewport {
            scale: 1.,
            size: map.size.as_vec2(),
            offset,
            clip_size: size.as_vec2(),
            scroll: Vec2::ZERO,
        },
    );
    let (sprite, transform) = projected.ok_or("partially visible quad")?;
    assert!(
        !bounds(&sprite, &transform, map, 1.).contains(rejected),
        "a point rejected by input must not contain displaced artwork"
    );
    let accepted = map.origin.as_vec2() + offset + Vec2::new(4., 16.);
    assert!(map.scene_point(accepted, size).is_some());
    assert!(bounds(&sprite, &transform, map, 1.).contains(accepted));
    assert_eq!(sprite.custom_size, Some(Vec2::new(24., 32.)));
    assert_eq!(sprite.rect, Some(Rect::new(8., 0., 32., 32.)));
    assert_eq!(transform.translation.z, 7. * 0.001);
    Ok(())
}

#[test]
fn real_edge_labels_reuse_dense_projected_entities() -> TestResult {
    use crate::play::{PlayView, play_channel};
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
        VisibleAppearance, WorldSpatialEntity,
        world_map::{MapViewHeader, WorldMapViewSnapshot},
    };
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    let origin = view.scene().view().origin();
    let right = origin.x + view.scene().view().columns() as i32 - 1;
    // The names move into the view; the ground tiles beside it are drawn past its edges.
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            first_visible_floor: 7,
        },
        tiles: [origin.x - 1, origin.x, right, right + 1]
            .map(|x| batch19_options::grass(x, origin.y + 1, 7))
            .to_vec(),
    })?;
    assert_eq!(view.scene().view().origin(), origin);
    let mut appearances = Vec::new();
    for (identity, x) in [(1, right), (2, origin.x)] {
        appearances.push(VisibleAppearance {
            entity: WorldSpatialEntity {
                motion: None,
                entity: EntityRef {
                    identity: [identity; 16],
                    generation: 1,
                },
                kind: EntityKind::Creature,
                position: ActorPosition {
                    x,
                    y: origin.y + 1,
                    floor: 7,
                },
                display_name: Some(
                    EntityDisplayName::new("Long boundary creature label")
                        .map_err(|e| format!("{e:?}"))?,
                ),
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            },
            look: None,
            light: None,
            forge_stacks: None,
        });
    }
    view.set_presentations(appearances)?;
    let scene = view.scene();
    let (width, height) = scene.view().viewport_px();
    let range = scene.minimap_quad_range();
    let mut expected = Vec::new();
    for (order, (quad, minimap)) in scene
        .tiles()
        .instances()
        .iter()
        .map(|q| (q, false))
        .chain(
            scene
                .sprites()
                .instances()
                .iter()
                .enumerate()
                .map(|(i, q)| (q, range.contains(&i))),
        )
        .enumerate()
    {
        let clip = if minimap {
            super::super::game_ui::shared::MINIMAP_SIZE.as_vec2()
        } else {
            Vec2::new(width as f32, height as f32)
        };
        if quad.position[0] < clip.x
            && quad.position[1] < clip.y
            && quad.position[0] + quad.size[0] > 0.
            && quad.position[1] + quad.size[1] > 0.
        {
            expected.push(order as f32 * 0.001);
        }
    }
    let total = scene.tiles().instances().len() + scene.sprites().instances().len();
    assert!(
        expected.len() < total,
        "the ground beside the view must be fully clipped"
    );
    let labels = &scene.sprites().instances()[scene.map_quads()..range.start];
    assert!(labels.len() > 2 * "Longboundarycreaturelabel".len());
    for quad in labels {
        let [x, y] = quad.position;
        assert!(
            x >= 0.
                && y >= 0.
                && x + quad.size[0] <= width as f32
                && y + quad.size[1] <= height as f32,
            "a label leaves the view at {x}, {y}"
        );
    }
    let mut host = HostOwner::new(None)?;
    let (link, _, _) = play_channel();
    host.play = Some(super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<SceneCache>()
        .init_resource::<Time>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size: UVec2::new(width + 64, height + 64),
        })
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    let first = app.world().resource::<SceneCache>().entities.clone();
    assert_eq!(first.len(), expected.len());
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().entities,
        first,
        "skipped quads must not create cache holes on refresh"
    );
    for (entity, z) in first.iter().zip(expected) {
        assert_eq!(
            app.world()
                .get::<Transform>(*entity)
                .ok_or("quad transform")?
                .translation
                .z,
            z
        );
    }
    let count = app
        .world_mut()
        .query_filtered::<Entity, With<WorldQuad>>()
        .iter(app.world())
        .count();
    assert_eq!(count, first.len(), "no orphan sprites after skipping quads");
    Ok(())
}

#[test]
fn clipping_crops_both_uv_axes_without_changing_tint_order_or_dpi() -> TestResult {
    let atlas = AtlasImage::new(32, 2, 2, vec![255; 64 * 64 * 4])?;
    let tint = [0.25, 0.5, 0.75, 0.5];
    let quad = QuadInstance {
        position: [-8., -4.],
        size: [32., 16.],
        uv: [0.25, 0.5, 0.75, 1.],
    };
    let viewport = QuadViewport {
        scale: 2.,
        size: Vec2::splat(128.),
        offset: Vec2::splat(32.),
        clip_size: Vec2::new(16., 8.),
        scroll: Vec2::ZERO,
    };
    let (sprite, transform) = project_quad(&quad, tint, 13, &Handle::default(), &atlas, viewport)
        .ok_or("visible intersection")?;
    assert_eq!(sprite.rect, Some(Rect::new(24., 40., 40., 56.)));
    assert_eq!(sprite.custom_size, Some(Vec2::new(8., 4.)));
    assert_eq!(
        sprite.color,
        Color::linear_rgba(tint[0], tint[1], tint[2], tint[3])
    );
    assert_eq!(transform.translation, Vec3::new(-12., 14., 13. * 0.001));
    Ok(())
}

#[test]
fn minimap_labels_clip_to_their_own_target_and_discard_invisible_glyphs() -> TestResult {
    let atlas = AtlasImage::new(32, 1, 1, vec![255; 32 * 32 * 4])?;
    let size = super::super::game_ui::shared::MINIMAP_SIZE.as_vec2();
    let viewport = QuadViewport {
        scale: 1.,
        size,
        offset: Vec2::ZERO,
        clip_size: size,
        scroll: Vec2::ZERO,
    };
    let mut labels = SpriteBatch::new();
    oteryn_renderer::name_text::label_quad_scaled(
        &mut labels,
        &atlas,
        0,
        [size.x - 4., size.y - 6.],
        100,
    )?;
    oteryn_renderer::name_text::label_quad_scaled(
        &mut labels,
        &atlas,
        0,
        [size.x, size.y - 6.],
        100,
    )?;
    let mut quads = labels.instances().iter();
    let (sprite, _) = project_quad(
        quads.next().ok_or("partial glyph")?,
        [1.; 4],
        0,
        &Handle::default(),
        &atlas,
        viewport,
    )
    .ok_or("partial glyph projected")?;
    assert_eq!(sprite.custom_size, Some(Vec2::new(4., 6.)));
    assert_eq!(sprite.rect, Some(Rect::new(0., 0., 16., 16.)));
    assert!(
        project_quad(
            quads.next().ok_or("outside glyph")?,
            [1.; 4],
            1,
            &Handle::default(),
            &atlas,
            viewport
        )
        .is_none()
    );
    Ok(())
}

#[test]
fn a_camera_scroll_moves_a_projected_quad_before_clipping() -> TestResult {
    let atlas = AtlasImage::new(32, 1, 1, vec![255; 32 * 32 * 4])?;
    let quad = QuadInstance {
        position: [16., 16.],
        size: [32., 32.],
        uv: [0., 0., 1., 1.],
    };
    let at = |scroll| {
        project_quad(
            &quad,
            [1.; 4],
            0,
            &Handle::default(),
            &atlas,
            QuadViewport {
                scale: 1.,
                size: Vec2::splat(96.),
                offset: Vec2::ZERO,
                clip_size: Vec2::splat(96.),
                scroll,
            },
        )
    };
    let (_, rest) = at(Vec2::ZERO).ok_or("visible")?;
    let (_, scrolled) = at(Vec2::new(-12., 6.)).ok_or("visible")?;
    assert_eq!(
        scrolled.translation - rest.translation,
        Vec3::new(-12., -6., 0.)
    );
    // Scrolled past the left edge, the quad is cropped rather than drawn outside the view.
    let (cropped, _) = at(Vec2::new(-24., 0.)).ok_or("partly visible")?;
    assert_eq!(cropped.custom_size, Some(Vec2::new(24., 32.)));
    Ok(())
}

#[test]
fn floor_fade_reaches_bevy_sprite_alpha() -> TestResult {
    use crate::play::{PlayView, play_channel};
    use oteryn_session::ActorPosition;
    use oteryn_session::world_map::{
        MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot,
    };
    let origin = ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let tile = |position| MapTile {
        position,
        items: vec![MapItem {
            definition: MapDefinition::Item(std::num::NonZeroU32::MIN),
            count: 1,
            sub_type: 0,
            origin: MapOrigin::DisplayOnly,
            appearance_id: 0,
        }],
        more: false,
        ground_speed: 0,
    };
    let mut map = WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [0; 32],
            bundle_digest: [0; 32],
            reset_epoch: 1,
            origin,
            first_visible_floor: 0,
        },
        tiles: vec![
            tile(origin),
            tile(ActorPosition {
                x: 101,
                y: 201,
                floor: 6,
            }),
        ],
    };
    let mut view = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
    view.set_live_map(&map)?;
    let mut host = HostOwner::new(None)?;
    let (link, _, _) = play_channel();
    host.play = Some(super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<SceneCache>()
        .init_resource::<Time>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size: UVec2::new(640, 480),
        })
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().floor_alpha.get(&6),
        Some(&1.0)
    );
    map.header.first_visible_floor = 7;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .set_live_map(&map)?;
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_millis(250));
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().floor_alpha.get(&6),
        Some(&0.5)
    );
    let mut query = app.world_mut().query::<&Sprite>();
    assert!(
        query
            .iter(app.world())
            .any(|sprite| sprite.color.alpha() == 0.5)
    );
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().floor_alpha.get(&6),
        Some(&0.0)
    );
    map.header.first_visible_floor = 0;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .set_live_map(&map)?;
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().floor_alpha.get(&6),
        Some(&0.5)
    );
    // A new position on the same floor does not come from set_live_map;
    // install a view at the teleport destination while keeping the scene cache.
    map.header.origin.x += 3;
    map.header.first_visible_floor = 7;
    for tile in &mut map.tiles {
        tile.position.x += 3;
    }
    let mut teleported = PlayView::new(TileCoord::new(103, 200), 7, &[])?;
    teleported.set_live_map(&map)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = teleported;
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_millis(10));
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().floor_alpha.get(&6),
        Some(&0.0)
    );

    // The previously hidden roof becomes the player's floor immediately.
    map.header.origin.floor = 6;
    map.header.first_visible_floor = 6;
    map.tiles = vec![tile(map.header.origin)];
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .set_live_map(&map)?;
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().floor_alpha.get(&6),
        Some(&1.0)
    );
    Ok(())
}

#[test]
fn floor_fade_keeps_short_steps_but_resets_discontinuous_camera_moves() {
    let mut cache = SceneCache::default();
    cache.update_fade_center((100, 200, 7));
    cache.floor_alpha.insert(6, 0.5);
    for center in [(101, 200, 7), (103, 202, 7), (105, 204, 7)] {
        cache.update_fade_center(center);
        assert_eq!(cache.floor_alpha.get(&6), Some(&0.5));
    }
    for center in [
        (105, 201, 7),
        (108, 201, 7),
        (108, 201, 6),
        (i32::MIN, 201, 6),
        (i32::MAX, 201, 6),
    ] {
        cache.floor_alpha.insert(6, 0.5);
        cache.update_fade_center(center);
        assert!(cache.floor_alpha.is_empty());
    }
}

/// A confirmed own step from (100, 100) that takes `duration_ms` (0: the default duration).
pub(super) fn stepped_to(x: i32, duration_ms: u32) -> oteryn_session::StepOutcome {
    use oteryn_session::{
        ActorPosition, AppliedDelta, CommandStatus, StepDisposition, StepOutcome,
        WorldSpatialObservation,
    };
    StepOutcome {
        step_wait_ms: duration_ms,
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
                    x,
                    y: 100,
                    floor: 7,
                },
            },
        }),
        world_object_overlay_delta: None,
        gate_message_id: None,
    }
}

fn other_player(x: i32) -> Result<oteryn_session::VisibleAppearance, Box<dyn std::error::Error>> {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, VisibleAppearance,
        WorldSpatialEntity,
    };
    Ok(VisibleAppearance {
        entity: WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: [3; 16],
                generation: 1,
            },
            position: ActorPosition {
                x,
                y: 100,
                floor: 7,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        },
        look: None,
        light: None,
        forge_stacks: None,
    })
}

#[test]
fn walking_projection_keeps_touch_controls_fixed_and_moves_world_quads() -> TestResult {
    use crate::play::{PlayView, play_channel};
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.enable_touch_controls();
    view.set_presentations(vec![other_player(103)?])?;
    view.apply(&stepped_to(101, 0))?;
    assert!(view.camera_offset(std::time::Instant::now()).is_some());
    let scene = view.scene();
    let count = scene.tiles().instances().len();
    let (w, h) = scene.view().viewport_px();
    // Touch controls are appended after world sprites, close to the bottom left.
    let (i, quad) = scene
        .sprites()
        .instances()
        .iter()
        .enumerate()
        .rev()
        .find(|(_, q)| q.position[0] < 200. && q.position[1] > h as f32 / 2.)
        .ok_or("touch quad")?;
    let expected = project_quad(
        quad,
        [1.; 4],
        count + i,
        &Handle::default(),
        scene.atlas(),
        QuadViewport {
            scale: 1.,
            size: Vec2::new(w as f32, h as f32),
            offset: Vec2::ZERO,
            clip_size: Vec2::new(w as f32, h as f32),
            scroll: Vec2::ZERO,
        },
    )
    .ok_or("fixed control")?
    .1;
    let standing = |quad: &QuadInstance, order| {
        project_quad(
            quad,
            [1.; 4],
            order,
            &Handle::default(),
            scene.atlas(),
            QuadViewport {
                scale: 1.,
                size: Vec2::new(w as f32, h as f32),
                offset: Vec2::ZERO,
                clip_size: Vec2::new(w as f32, h as f32),
                scroll: Vec2::ZERO,
            },
        )
        .map(|(_, transform)| transform)
    };
    let backdrop = standing(&scene.tiles().instances()[0], 0).ok_or("backdrop")?;
    let actor_at = scene.view().tile_to_screen(TileCoord::new(103, 100));
    let (actor, quad) = scene
        .sprites()
        .instances()
        .iter()
        .enumerate()
        .find(|(_, quad)| quad.position == actor_at)
        .ok_or("actor quad")?;
    let actor = standing(quad, count + actor).ok_or("actor")?;
    let (link, _, _) = play_channel();
    let mut host = HostOwner::new(None)?;
    host.play = Some(super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<SceneCache>()
        .init_resource::<Time>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size: UVec2::new(w, h),
        })
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    let entity = app
        .world()
        .resource::<SceneCache>()
        .entities
        .iter()
        .find(|e| {
            app.world()
                .get::<Transform>(**e)
                .is_some_and(|t| t.translation.z == expected.translation.z)
        })
        .ok_or("projected control")?;
    assert_eq!(app.world().get::<Transform>(*entity), Some(&expected));
    let drawn = |z: f32| {
        app.world()
            .resource::<SceneCache>()
            .entities
            .iter()
            .filter_map(|e| app.world().get::<Transform>(*e))
            .find(|t| t.translation.z == z)
            .copied()
    };
    assert_eq!(
        drawn(0.),
        Some(backdrop),
        "the black backdrop covers the view, so it must not leave a strip"
    );
    let walked = drawn(actor.translation.z).ok_or("walked actor")?;
    assert!(
        walked.translation.x > actor.translation.x,
        "the world scrolls during a walk"
    );
    Ok(())
}

#[test]
fn resource_gauges_do_not_duplicate_sidebar_hud_in_bevy_scene() -> TestResult {
    use crate::play::{PlayView, play_channel};
    use oteryn_session::ActorVitals;

    let (link, _, outbox) = play_channel();
    link.use_shared_frontend();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let mut preferences = view.preferences().clone();
    preferences.resource_hud.combo = false;
    preferences.health_circle = false;
    view.set_preferences(preferences.clone())?;
    let (width, height) = view.scene().view().viewport_px();
    let mut host = HostOwner::new(None)?;
    host.play = Some(super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<SceneCache>()
        .init_resource::<Time>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size: UVec2::new(width, height),
        })
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    let baseline = app.world().resource::<SceneCache>().entities.len();
    for (health, harmony, serene) in [(50, 3, true), (100, 0, false)] {
        outbox.push(vec![oteryn_session::SessionEvent::ActorVitals(
            oteryn_session::AppliedDelta {
                server_sequence: u64::from(health),
                base_revision: 0,
                new_revision: 1,
                value: ActorVitals {
                    health,
                    max_health: 100,
                    mana: 20,
                    max_mana: 40,
                    harmony,
                    serene,
                    ..default()
                },
            },
        )]);
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let play = host.play.as_mut().ok_or("play")?;
            play.view.tick(&play.link).map_err(|_| "session ended")?;
            assert_eq!(play.view.actor_vitals().map(|v| v.health), Some(health));
        }
        app.update();
        assert_eq!(
            app.world().resource::<SceneCache>().entities.len(),
            baseline
        );
    }
    // Removing corner gauges must preserve the actor-following combo gauge.
    preferences.resource_hud.combo = true;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .set_preferences(preferences.clone())?;
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().entities.len(),
        baseline + 5
    );
    // Native circle quads are still replaced by Bevy's configurable circle renderer.
    preferences.health_circle = true;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .set_preferences(preferences)?;
    app.update();
    assert_eq!(
        app.world().resource::<SceneCache>().entities.len(),
        baseline + 5
    );
    Ok(())
}

#[test]
fn constant_uv_preserves_texel_tint_clipping_and_dpi() -> TestResult {
    let atlas = AtlasImage::new(
        2,
        1,
        1,
        vec![
            0, 0, 0, 255, 128, 64, 192, 128, 255, 0, 0, 255, 0, 255, 0, 255,
        ],
    )?;
    let quad = QuadInstance {
        position: [-8., -4.],
        size: [32., 16.],
        uv: [0.75, 0.25, 0.75, 0.25],
    };
    let (sprite, transform) = project_quad(
        &quad,
        [0.5, 0.25, 1., 0.5],
        3,
        &Handle::default(),
        &atlas,
        QuadViewport {
            scale: 2.,
            size: Vec2::splat(64.),
            offset: Vec2::ZERO,
            clip_size: Vec2::new(16., 8.),
            scroll: Vec2::ZERO,
        },
    )
    .ok_or("palette quad")?;
    assert_eq!(
        sprite.rect, None,
        "constant sampling must not use an empty source rectangle"
    );
    let expected = Color::srgba_u8(128, 64, 192, 128).to_linear();
    assert_eq!(
        sprite.color.to_linear(),
        LinearRgba::new(
            expected.red * 0.5,
            expected.green * 0.25,
            expected.blue,
            expected.alpha * 0.5,
        )
    );
    assert_eq!(sprite.custom_size, Some(Vec2::new(8., 4.)));
    assert_eq!(transform.translation, Vec3::new(-12., 14., 0.003));
    Ok(())
}

#[test]
fn shared_map_has_a_single_complete_backdrop_blue_only_on_the_surface() -> TestResult {
    let sea = Color::from(Color::srgb_u8(39, 76, 165).to_linear());
    for (floor, colour) in [(6, Color::BLACK), (7, sea), (-7, sea), (8, Color::BLACK)] {
        backdrop_of(floor, colour)?;
    }
    // The night darkens the sea like the rest of the map.
    let night = void_colour(7, [51; 3]).to_linear();
    assert!((night.blue - sea.to_linear().blue / 5.).abs() < 1e-6);
    Ok(())
}

fn backdrop_of(floor: i16, colour: Color) -> TestResult {
    use crate::play::{PlayView, play_channel};
    let mut view = PlayView::new(TileCoord::new(100, 100), floor, &[])?;
    view.use_shared_frontend();
    let (width, height) = view.scene().view().viewport_px();
    let (link, _commands, _events) = play_channel();
    link.use_shared_frontend();
    let mut host = HostOwner::new(None)?;
    host.play = Some(super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<SceneCache>()
        .init_resource::<Time>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .init_resource::<WorldViewport>()
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    for padding in [0, 1, 25, 100] {
        let map = WorldViewport {
            origin: UVec2::new(228, 269),
            size: UVec2::new(width + padding, height + padding),
        };
        app.insert_resource(map);
        app.update();
        let quads = app
            .world_mut()
            .query_filtered::<(&Sprite, &Transform), With<WorldQuad>>()
            .iter(app.world())
            .filter(|(_, t)| t.translation.z < 0.)
            .collect::<Vec<_>>();
        let [(sprite, transform)] = quads.as_slice() else {
            return Err("expected one solid map background".into());
        };
        let rect = bounds(sprite, transform, map, 1.);
        assert_eq!(
            rect.min,
            map.origin.as_vec2() + Vec2::splat((padding / 2) as f32)
        );
        assert_eq!(rect.size(), Vec2::new(width as f32, height as f32));
        assert_eq!(sprite.color, colour);
    }
    Ok(())
}

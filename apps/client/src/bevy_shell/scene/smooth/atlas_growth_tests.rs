use super::*;
use crate::play::{PlayView, Pushed, play_channel};
use bevy::{asset::AssetPlugin, ecs::message::Messages};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
    VisibleAppearance, WorldSpatialEntity,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The first name needs glyph cells, so the drawn atlas becomes larger.
fn push(app: &mut App, name: Option<&str>, light: Option<(u8, u8)>) -> TestResult {
    let mut host = app.world_mut().non_send_mut::<HostOwner>();
    host.play
        .as_mut()
        .ok_or("play")?
        .view
        .apply_pushed(&Pushed {
            world_clock: Some(oteryn_session::world_clock::WorldClock {
                tibian_minute: 720,
                light_level: 255,
                light_color: 215,
            }),
            appearances: Some(vec![VisibleAppearance {
                entity: WorldSpatialEntity {
                    motion: None,
                    display_name: name
                        .map(EntityDisplayName::new)
                        .transpose()
                        .map_err(|_| "name")?,
                    kind: EntityKind::Player,
                    entity: EntityRef {
                        identity: [1; 16],
                        generation: 1,
                    },
                    position: ActorPosition {
                        x: 0,
                        y: 0,
                        floor: 7,
                    },
                    detail: EntityDetail::Actor {
                        direction: StepDirection::South,
                        appearance_ref: 1,
                        health_percent: 100,
                    },
                },
                look: None,
                light,
                forge_stacks: None,
            }]),
            ..default()
        })?;
    Ok(())
}

fn fixture() -> TestResult<App> {
    let mut host = HostOwner::new(None)?;
    let (link, _, _) = play_channel();
    host.play = Some(super::super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(0, 0), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<ColorMaterial>()
        .insert_non_send(host)
        .init_resource::<SceneCache>()
        .insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size: UVec2::new(640, 480),
        })
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    Ok(app)
}

/// Runs one frame. Bevy rebuilds a 2D material's texture binding only on this event.
fn frame_rebuilds_material(app: &mut App) -> bool {
    app.update();
    app.world_mut()
        .resource_mut::<Messages<AssetEvent<ColorMaterial>>>()
        .drain()
        .any(|event| matches!(event, AssetEvent::Modified { .. }))
}

fn image_width(app: &App) -> TestResult<u32> {
    let cache = app.world().resource::<SceneCache>();
    let images = app.world().resource::<Assets<Image>>();
    let handle = cache.atlas_image().ok_or("atlas image")?;
    Ok(images.get(handle).ok_or("image")?.width())
}

#[test]
fn a_grown_atlas_rebinds_the_lit_material_on_this_and_the_next_frame() -> TestResult {
    let mut app = fixture()?;
    push(&mut app, None, Some((8, 215)))?;
    app.update();
    app.update();
    let width = image_width(&app)?;
    push(&mut app, Some("ABCDEF"), Some((8, 215)))?;
    assert!(frame_rebuilds_material(&mut app));
    assert!(image_width(&app)? > width);
    // The atlas can also grow in a frame without light, so every lit frame binds again.
    assert!(frame_rebuilds_material(&mut app));
    Ok(())
}

/// Whether a texture coordinate lies on the border of two 32-pixel atlas cells.
fn on_cell_border(texel: f32) -> bool {
    let cell = texel / 32.;
    (cell - cell.round()).abs() * 32. < 0.005
}

#[test]
fn no_drawn_quad_samples_on_the_border_of_the_next_atlas_cell() -> TestResult {
    let mut app = fixture()?;
    push(&mut app, Some("A"), None)?;
    app.update();
    app.update();
    let mut sprites = app.world_mut().query_filtered::<&Sprite, With<WorldQuad>>();
    let mut rects = 0;
    for rect in sprites.iter(app.world()).filter_map(|sprite| sprite.rect) {
        rects += 1;
        let edges = [rect.min.x, rect.min.y, rect.max.x, rect.max.y];
        assert!(!edges.into_iter().any(on_cell_border), "{rect:?}");
    }
    assert!(rects > 0);

    push(&mut app, Some("A"), Some((8, 215)))?;
    app.update();
    app.update();
    let world = app.world();
    let cache = world.resource::<SceneCache>();
    let handle = cache.atlas_image().ok_or("atlas image")?;
    let image = world.resource::<Assets<Image>>();
    let size = image.get(handle).ok_or("image")?.size_f32();
    let meshes = world.resource::<Assets<Mesh>>();
    let mut vertices = 0;
    for (_, handle) in &cache.smooth.batches {
        let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) = meshes
            .get(handle)
            .and_then(|mesh| mesh.attribute(Mesh::ATTRIBUTE_UV_0))
        else {
            return Err("mesh coordinates".into());
        };
        vertices += uvs.len();
        for [u, v] in uvs {
            assert!(
                !on_cell_border(u * size.x) && !on_cell_border(v * size.y),
                "{u} {v}"
            );
        }
    }
    assert!(vertices > 0);
    Ok(())
}

#[test]
fn an_atlas_grown_in_daylight_is_rebound_when_the_light_returns() -> TestResult {
    let mut app = fixture()?;
    push(&mut app, None, Some((8, 215)))?;
    app.update();
    app.update();
    let width = image_width(&app)?;
    push(&mut app, Some("ABCDEF"), None)?;
    frame_rebuilds_material(&mut app);
    frame_rebuilds_material(&mut app);
    assert!(image_width(&app)? > width);
    push(&mut app, Some("ABCDEF"), Some((8, 215)))?;
    assert!(frame_rebuilds_material(&mut app));
    let cache = &app.world().resource::<SceneCache>();
    let material = cache.smooth.material.as_ref().ok_or("material")?;
    let materials = app.world().resource::<Assets<ColorMaterial>>();
    assert_eq!(
        materials.get(material).and_then(|m| m.texture.as_ref()),
        cache.atlas_image()
    );
    Ok(())
}

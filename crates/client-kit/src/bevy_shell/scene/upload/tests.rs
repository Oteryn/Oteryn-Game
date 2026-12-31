use super::*;
use crate::map::World as MapWorld;
use crate::scene::Scene;
use bevy::ecs::message::Messages;
use oteryn_renderer::TileCoord;
use std::sync::Arc;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn scene() -> TestResult<Scene> {
    Ok(Scene::centered_on(
        Arc::new(MapWorld::builtin()?),
        None,
        TileCoord::new(0, 0),
        crate::input::StepDir::South,
        &[],
    )?)
}

/// Runs one frame and tells whether Bevy saw a changed image.
fn frame(app: &mut App, scene: &Scene) -> bool {
    app.world_mut()
        .resource_scope(|world, mut cache: Mut<SceneCache>| {
            cache.follow_atlas(scene, &mut world.resource_mut::<Assets<Image>>());
        });
    app.update();
    app.world_mut()
        .resource_mut::<Messages<AssetEvent<Image>>>()
        .drain()
        .any(|event| matches!(event, AssetEvent::Modified { .. }))
}

fn waiting(app: &App) -> Vec<u16> {
    let cells = &app.world().resource::<SceneCache>().upload.cells;
    cells.pixels.keys().copied().collect()
}

fn image(app: &App) -> Option<&[u8]> {
    let handle = app.world().resource::<SceneCache>().image.as_ref()?;
    let images = app.world().resource::<Assets<Image>>();
    images.get(handle)?.data.as_deref()
}

#[test]
fn a_new_cell_is_sent_alone_and_only_growth_replaces_the_image() -> TestResult {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_resource::<SceneCache>();
    let mut scene = scene()?;
    frame(&mut app, &scene);
    scene.write_letters("a")?;
    // The atlas has room for letters from the start, so the image is made too small here.
    app.world_mut()
        .resource_mut::<SceneCache>()
        .upload
        .cells
        .size
        .y /= 2;
    assert!(frame(&mut app, &scene), "a new size replaces the image");
    assert!(waiting(&app).is_empty());

    scene.write_letters("b")?;
    assert!(!frame(&mut app, &scene));
    let sent = waiting(&app);
    assert_eq!(sent.len(), 1);
    assert_eq!(image(&app), Some(scene.atlas().rgba()));

    scene.write_letters("ab")?;
    assert!(!frame(&mut app, &scene));
    assert_eq!(waiting(&app), sent, "known letters send nothing");

    let mut render = Cells::default();
    let mut cache = app.world_mut().resource_mut::<SceneCache>();
    render.follow(&mut cache.upload.cells);
    assert!(cache.upload.cells.pixels.is_empty());
    assert_eq!(render.pixels.keys().copied().collect::<Vec<_>>(), sent);
    let mut grown = Cells {
        size: render.size * 2,
        image: render.image,
        ..default()
    };
    render.follow(&mut grown);
    assert!(
        render.pixels.is_empty(),
        "cells of the old size are dropped"
    );
    Ok(())
}

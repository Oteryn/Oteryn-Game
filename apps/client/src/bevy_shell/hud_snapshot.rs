//! Explicit local GPU readback of the offline HUD, outside the shipping binary.
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, ScreenshotCaptured},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Resource)]
struct Snapshot {
    path: PathBuf,
    started: Instant,
    frames: u32,
    pending: bool,
}

pub(super) fn install(app: &mut App) {
    if let Some(output) = std::env::var_os("OTERYN_HUD_TEST_PNG") {
        app.insert_resource(Snapshot {
            path: output.into(),
            started: Instant::now(),
            frames: 0,
            pending: false,
        })
        .add_systems(Last, request);
    }
}

fn request(
    mut commands: Commands,
    mut shot: ResMut<Snapshot>,
    mut exit: MessageWriter<AppExit>,
    assets: Res<AssetServer>,
    skins: Res<crate::bevy_shell::ui::Skins>,
    text: Query<&bevy::text::TextLayoutInfo>,
) {
    if shot.started.elapsed() > Duration::from_secs(60) {
        exit.write(AppExit::error());
        return;
    }
    if shot.pending
        || !assets.is_loaded_with_dependencies(skins.frame.id())
        || !text.iter().any(|layout| !layout.glyphs.is_empty())
    {
        return;
    }
    shot.frames += 1;
    if shot.frames < 24 || shot.started.elapsed() < Duration::from_secs(3) {
        return;
    }
    shot.pending = true;
    commands.spawn(Screenshot::primary_window()).observe(save);
}

fn save(
    event: On<ScreenshotCaptured>,
    mut shot: ResMut<Snapshot>,
    mut exit: MessageWriter<AppExit>,
) {
    let image = event
        .image
        .clone()
        .try_into_dynamic()
        .expect("HUD readback");
    let rgba = image.to_rgba8();
    // Require both the offline player and visible interface text before accepting a frame.
    let mut red = 0;
    let mut light = 0;
    for pixel in rgba.pixels() {
        let [r, g, b, _] = pixel.0;
        red += usize::from(r > 160 && g < 80 && b < 80);
        light += usize::from(r > 155 && g > 155 && b > 155);
    }
    if red < 20 || light < 100 {
        shot.pending = false;
        return;
    }
    let tmp = tempfile::Builder::new()
        .suffix(".png")
        .tempfile_in(shot.path.parent().unwrap())
        .expect("HUD directory")
        .into_temp_path();
    image.save(&tmp).expect("write PNG");
    tmp.persist_noclobber(&shot.path).expect("publish PNG");
    exit.write(AppExit::Success);
}

#[test]
#[ignore = "requires a desktop, GPU and local UI assets"]
fn offline_hud_png() -> Result<(), Box<dyn std::error::Error>> {
    let output = PathBuf::from(
        std::env::var_os("OTERYN_HUD_TEST_PNG").ok_or("missing OTERYN_HUD_TEST_PNG")?,
    );
    assert!(
        !output.exists()
            && output.is_absolute()
            && output.extension().is_some_and(|ext| ext == "png")
    );
    super::run(Vec::new())?;
    assert!(output.is_file());
    Ok(())
}

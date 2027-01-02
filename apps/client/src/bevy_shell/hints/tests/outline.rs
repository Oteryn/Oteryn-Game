//! The outline of the thing under the pointer, in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, actor, scenario, show_actors};
use crate::bevy_shell::hints::outline::{Outline, OutlineMaterial};
use oteryn_renderer::TileCoord;

const RAT: TileCoord = TileCoord::new(102, 99);
const EMPTY: TileCoord = TileCoord::new(102, 101);

fn one_creature(owner: &mut HostOwner) -> TestResult {
    let entity = oteryn_session::EntityRef {
        identity: [5; 16],
        generation: 1,
    };
    let kind = oteryn_session::EntityKind::Creature;
    show_actors(owner, vec![actor(kind, entity, "Rat", [102, 99])])
}

/// Where the outline lies on the window, in physical pixels, while it shows.
fn outline(app: &mut App) -> Option<Rect> {
    let world = app.world_mut();
    let factor = world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(world)
        .ok()?
        .scale_factor();
    let viewport = *world.resource::<WorldViewport>();
    let (at, visibility) = world
        .query_filtered::<(&Transform, &Visibility), With<Outline>>()
        .single(world)
        .ok()?;
    let centre = at.translation.truncate() * Vec2::new(factor, -factor)
        + viewport.origin.as_vec2()
        + viewport.size.as_vec2() / 2.;
    (*visibility == Visibility::Visible)
        .then(|| Rect::from_center_size(centre, at.scale.truncate() * factor))
}

#[test]
fn only_the_creature_under_the_pointer_has_an_outline() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| one_creature(owner))?;
            client.hover_tile(EMPTY)?;
            client.app.update();
            assert_eq!(outline(&mut client.app), None, "{size:?}: a bare tile");

            let point = client.hover_tile(RAT)?;
            client.wait("the outline", |app| outline(app).is_some())?;
            let shown = outline(&mut client.app).ok_or("outline")?;
            let side = {
                let owner = client.app.world().non_send::<HostOwner>();
                let play = owner.play.as_ref().ok_or("play")?;
                play.view.scene().view().tile_px() as f32
            };
            // One source pixel more than the tile of 32 on every side.
            assert!(
                (shown.center() - point).abs().max_element() <= 2.
                    && (shown.size() - side * 34. / 32.).abs().max_element() <= 1.,
                "{size:?}: {shown:?} is not around the tile of {side} pixels at {point}"
            );
            let world = client.app.world_mut();
            let material = world
                .query_filtered::<&MeshMaterial2d<OutlineMaterial>, With<Outline>>()
                .single(world)?
                .0
                .clone();
            let shape = world
                .resource::<Assets<OutlineMaterial>>()
                .get(&material)
                .and_then(|material| material.shape.as_ref())
                .and_then(|shape| world.resource::<Assets<Image>>().get(shape))
                .ok_or("the shape")?;
            assert_eq!(shape.size(), UVec2::splat(32), "{size:?}");

            client.hover_tile(EMPTY)?;
            client.wait("no outline without the pointer", |app| {
                outline(app).is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn a_window_over_the_map_and_the_option_take_the_outline_away() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| one_creature(owner))?;
            client.hover_tile(RAT)?;
            client.wait("the outline", |app| outline(app).is_some())?;

            client.open_options(&["options.advanced", "options.page.Interface"])?;
            client.hover_tile(RAT)?;
            client.app.update();
            assert_eq!(outline(&mut client.app), None, "{size:?}: under a window");

            client.option_click("interface.highlight_mouse_target")?;
            client.close_options()?;
            client.hover_tile(RAT)?;
            for _ in 0..3 {
                client.app.update();
                assert_eq!(outline(&mut client.app), None, "{size:?}: turned off");
            }
        }
        Ok(())
    })
}
